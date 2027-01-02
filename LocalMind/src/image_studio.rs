use anyhow::{bail, Context, Result};
use sha2::{Digest, Sha256};
use std::{
    fs::{self, File},
    io::{Read, Write},
    path::{Path, PathBuf},
    process::{Child, Command, Stdio},
    sync::{
        atomic::{AtomicBool, Ordering},
        mpsc::{self, Receiver, Sender, TryRecvError},
        Arc,
    },
    thread,
    time::Duration,
};

const MODEL_FILE: &str = "sd_xl_base_1.0.safetensors";
const MODEL_URL: &str = "https://huggingface.co/stabilityai/stable-diffusion-xl-base-1.0/resolve/462165984030d82259a11f4367a4eed129e94a7b/sd_xl_base_1.0.safetensors";
const MODEL_SHA256: &str = "31e35c80fc4829d14f90153f4c74cd59c90b779f6afe05a74cd6120b893f7e5b";
const MODEL_APPROX_BYTES: u64 = 6_940_000_000;
const PROGRESS_INTERVAL_BYTES: u64 = 8 * 1024 * 1024;

#[derive(Clone, Debug)]
pub enum ImageDownloadStatus {
    Idle,
    Downloading { done: u64, total: Option<u64> },
    Verifying,
    Ready,
    Canceled,
    Failed(String),
}

enum ImageDownloadEvent {
    Progress(u64, Option<u64>),
    Verifying,
    Finished,
    Canceled,
    Failed(String),
}

enum ImageGenerationEvent {
    Finished(PathBuf),
    Canceled,
    Failed(String),
}

pub struct ImageStudioState {
    pub prompt: String,
    pub negative_prompt: String,
    pub width: u32,
    pub height: u32,
    pub steps: u32,
    pub cfg_scale: f32,
    pub random_seed: bool,
    pub seed: i64,
    pub use_cpu_backend: bool,
    pub download_status: ImageDownloadStatus,
    pub is_generating: bool,
    pub generation_message: String,
    pub last_error: Option<String>,
    pub preview: Option<egui::TextureHandle>,
    pub saved_path: Option<PathBuf>,
    model_dir: PathBuf,
    temp_dir: PathBuf,
    last_output_dir_file: PathBuf,
    last_output_dir: PathBuf,
    download_rx: Option<Receiver<ImageDownloadEvent>>,
    download_cancel: Option<Arc<AtomicBool>>,
    generation_rx: Option<Receiver<ImageGenerationEvent>>,
    generation_cancel: Option<Arc<AtomicBool>>,
    preview_path: Option<PathBuf>,
}

impl ImageStudioState {
    pub fn new(data_dir: &Path) -> Self {
        let model_dir = data_dir.join("image_models");
        let temp_dir = data_dir.join("image_temp");
        let _ = fs::create_dir_all(&model_dir);

        // Results are temporary by design. Remove leftovers from a previous session.
        let _ = fs::remove_dir_all(&temp_dir);
        let _ = fs::create_dir_all(&temp_dir);

        let last_output_dir_file = data_dir.join("image_output_directory.txt");
        let saved_directory = fs::read_to_string(&last_output_dir_file)
            .ok()
            .map(|value| PathBuf::from(value.trim()))
            .filter(|path| path.is_dir());
        let last_output_dir = saved_directory
            .or_else(dirs::picture_dir)
            .unwrap_or_else(|| data_dir.to_path_buf());

        let model_installed = model_dir.join(MODEL_FILE).metadata()
            .map(|metadata| metadata.is_file() && metadata.len() > 5_000_000_000)
            .unwrap_or(false);

        Self {
            prompt: String::new(),
            negative_prompt: "blurry, low quality, distorted, artifacts".to_owned(),
            width: 1024,
            height: 1024,
            steps: 30,
            cfg_scale: 7.0,
            random_seed: true,
            seed: 42,
            use_cpu_backend: false,
            download_status: if model_installed {
                ImageDownloadStatus::Ready
            } else {
                ImageDownloadStatus::Idle
            },
            is_generating: false,
            generation_message: String::new(),
            last_error: None,
            preview: None,
            saved_path: None,
            model_dir,
            temp_dir,
            last_output_dir_file,
            last_output_dir,
            download_rx: None,
            download_cancel: None,
            generation_rx: None,
            generation_cancel: None,
            preview_path: None,
        }
    }

    pub fn model_path(&self) -> PathBuf {
        self.model_dir.join(MODEL_FILE)
    }

    pub fn model_installed(&self) -> bool {
        self.model_path().metadata()
            .map(|metadata| metadata.is_file() && metadata.len() > 5_000_000_000)
            .unwrap_or(false)
    }

    pub fn start_model_download(&mut self) {
        if self.download_rx.is_some() || self.model_installed() {
            return;
        }

        self.last_error = None;
        self.download_status = ImageDownloadStatus::Downloading {
            done: 0,
            total: Some(MODEL_APPROX_BYTES),
        };
        let (tx, rx) = mpsc::channel();
        let cancel = Arc::new(AtomicBool::new(false));
        self.download_cancel = Some(cancel.clone());
        self.download_rx = Some(rx);
        let folder = self.model_dir.clone();

        thread::spawn(move || {
            match download_sdxl(&folder, &tx, &cancel) {
                Ok(Some(_path)) => {
                    let _ = tx.send(ImageDownloadEvent::Finished);
                }
                Ok(None) => {
                    let _ = tx.send(ImageDownloadEvent::Canceled);
                }
                Err(error) => {
                    let _ = tx.send(ImageDownloadEvent::Failed(format!("{error:#}")));
                }
            }
        });
    }

    pub fn cancel_download(&mut self) {
        if let Some(cancel) = &self.download_cancel {
            cancel.store(true, Ordering::SeqCst);
        }
    }

    pub fn cancel_generation(&mut self) {
        if let Some(cancel) = &self.generation_cancel {
            cancel.store(true, Ordering::SeqCst);
            self.generation_message = "Запрашиваю остановку генерации…".to_owned();
        }
    }

    pub fn start_generation(&mut self, cli_path: PathBuf) -> Result<()> {
        if self.is_generating {
            bail!("An image is already being generated");
        }
        if self.prompt.trim().is_empty() {
            bail!("Сначала напишите, какое изображение нужно создать.");
        }
        if !self.model_installed() {
            bail!("Сначала скачайте модель SDXL Base 1.0.");
        }
        if !cli_path.is_file() {
            bail!("Не найден локальный движок генерации изображений.");
        }
        if !matches!(self.width, 768 | 1024) || !matches!(self.height, 768 | 1024) {
            bail!("Выбрано неподдерживаемое разрешение.");
        }
        if !(10..=60).contains(&self.steps) {
            bail!("Количество шагов должно быть от 10 до 60.");
        }

        fs::create_dir_all(&self.temp_dir)?;
        let output_path = self.temp_dir.join(format!("image-{}.png", uuid::Uuid::new_v4()));
        let model_path = self.model_path();
        let prompt = self.prompt.trim().to_owned();
        let negative_prompt = self.negative_prompt.trim().to_owned();
        let width = self.width;
        let height = self.height;
        let steps = self.steps;
        let cfg_scale = self.cfg_scale;
        let seed = if self.random_seed { -1 } else { self.seed.max(0) };
        let (tx, rx) = mpsc::channel();
        let cancel = Arc::new(AtomicBool::new(false));
        let thread_cancel = cancel.clone();

        self.generation_rx = Some(rx);
        self.generation_cancel = Some(cancel);
        self.is_generating = true;
        self.generation_message = "Генерация выполняется локально. Это может занять несколько минут…".to_owned();
        self.last_error = None;
        thread::spawn(move || {
            let result = run_generation(
                &cli_path,
                &model_path,
                &output_path,
                &prompt,
                &negative_prompt,
                width,
                height,
                steps,
                cfg_scale,
                seed,
                &thread_cancel,
            );
            match result {
                Ok(()) => {
                    let _ = tx.send(ImageGenerationEvent::Finished(output_path));
                }
                Err(GenerationFailure::Canceled) => {
                    let _ = tx.send(ImageGenerationEvent::Canceled);
                }
                Err(GenerationFailure::Failed(message)) => {
                    let _ = tx.send(ImageGenerationEvent::Failed(message));
                }
            }
        });

        Ok(())
    }

    pub fn poll(&mut self, ctx: &egui::Context) {
        let mut download_events = Vec::new();
        let mut download_disconnected = false;
        if let Some(rx) = &self.download_rx {
            loop {
                match rx.try_recv() {
                    Ok(event) => download_events.push(event),
                    Err(TryRecvError::Empty) => break,
                    Err(TryRecvError::Disconnected) => {
                        download_disconnected = true;
                        break;
                    }
                }
            }
        }

        for event in download_events {
            match event {
                ImageDownloadEvent::Progress(done, total) => {
                    self.download_status = ImageDownloadStatus::Downloading { done, total };
                }
                ImageDownloadEvent::Verifying => {
                    self.download_status = ImageDownloadStatus::Verifying;
                }
                ImageDownloadEvent::Finished => {
                    self.download_status = ImageDownloadStatus::Ready;
                    self.download_rx = None;
                    self.download_cancel = None;
                }
                ImageDownloadEvent::Canceled => {
                    self.download_status = ImageDownloadStatus::Canceled;
                    self.download_rx = None;
                    self.download_cancel = None;
                }
                ImageDownloadEvent::Failed(error) => {
                    self.download_status = ImageDownloadStatus::Failed(error.clone());
                    self.last_error = Some(error);
                    self.download_rx = None;
                    self.download_cancel = None;
                }
            }
        }

        if download_disconnected && self.download_rx.is_some() {
            self.download_status = ImageDownloadStatus::Failed(
                "Загрузчик модели завершился без результата.".to_owned()
            );
            self.download_rx = None;
            self.download_cancel = None;
        }

        let mut generation_event = None;
        let mut generation_disconnected = false;
        if let Some(rx) = &self.generation_rx {
            match rx.try_recv() {
                Ok(event) => generation_event = Some(event),
                Err(TryRecvError::Disconnected) => generation_disconnected = true,
                Err(TryRecvError::Empty) => {}
            }
        }

        if let Some(event) = generation_event {
            self.is_generating = false;
            self.generation_rx = None;
            self.generation_cancel = None;
            match event {
                ImageGenerationEvent::Finished(path) => {
                    let result = fs::read(&path)
                        .map_err(anyhow::Error::from)
                        .and_then(|bytes| {
                            let decoded = image::load_from_memory(&bytes)
                                .context("Не удалось открыть сгенерированное изображение")?
                                .into_rgba8();
                            let size = [decoded.width() as usize, decoded.height() as usize];
                            let color = egui::ColorImage::from_rgba_unmultiplied(size, decoded.as_raw());
                            Ok(ctx.load_texture(
                                "image-studio-result",
                                color,
                                egui::TextureOptions::LINEAR,
                            ))
                        });
                    match result {
                        Ok(texture) => {
                            if let Some(previous_path) = self.preview_path.take() {
                                let _ = fs::remove_file(previous_path);
                            }
                            self.saved_path = None;
                            self.preview = Some(texture);
                            self.preview_path = Some(path);
                            self.generation_message = "Изображение готово. Сохраните его в нужную папку.".to_owned();
                        }
                        Err(error) => {
                            self.last_error = Some(format!("Не удалось показать результат: {error:#}"));
                        }
                    }
                }
                ImageGenerationEvent::Canceled => {
                    self.generation_message = "Генерация отменена.".to_owned();
                }
                ImageGenerationEvent::Failed(error) => {
                    self.last_error = Some(error);
                    self.generation_message = "Не удалось создать изображение.".to_owned();
                }
            }
        } else if generation_disconnected {
            self.is_generating = false;
            self.generation_rx = None;
            self.generation_cancel = None;
            self.last_error = Some("Процесс генерации завершился без результата.".to_owned());
        }
    }

    pub fn is_busy(&self) -> bool {
        self.download_rx.is_some() || self.is_generating
    }

    pub fn save_result(&mut self) -> Result<bool> {
        let Some(source) = self.preview_path.as_ref() else {
            bail!("Сначала создайте изображение.");
        };

        let mut dialog = rfd::FileDialog::new().set_file_name("LocalMind-image.png");
        if self.last_output_dir.is_dir() {
            dialog = dialog.set_directory(&self.last_output_dir);
        }
        let Some(mut destination) = dialog.save_file() else {
            return Ok(false);
        };
        if destination.extension().and_then(|extension| extension.to_str())
            .map(|extension| !extension.eq_ignore_ascii_case("png"))
            .unwrap_or(true)
        {
            destination.set_extension("png");
        }

        fs::copy(source, &destination)
            .with_context(|| format!("Не удалось сохранить изображение в {}", destination.display()))?;
        if let Some(parent) = destination.parent() {
            self.last_output_dir = parent.to_path_buf();
            let _ = fs::write(
                &self.last_output_dir_file,
                self.last_output_dir.to_string_lossy().as_bytes(),
            );
        }
        self.saved_path = Some(destination);
        Ok(true)
    }

    pub fn open_saved_location(&self) {
        let Some(path) = &self.saved_path else { return; };
        #[cfg(windows)]
        {
            let argument = format!("/select,{}", path.display());
            let _ = Command::new("explorer.exe").arg(argument).spawn();
        }
    }

    pub fn clear_models(&mut self) -> Result<()> {
        if self.download_rx.is_some() {
            bail!("Сначала отмените загрузку модели изображений и дождитесь её остановки.");
        }
        if self.model_dir.exists() {
            fs::remove_dir_all(&self.model_dir)
                .context("Не удалось удалить каталог моделей изображений")?;
        }
        fs::create_dir_all(&self.model_dir)?;
        self.download_status = ImageDownloadStatus::Idle;
        Ok(())
    }
}

impl Drop for ImageStudioState {
    fn drop(&mut self) {
        if let Some(cancel) = &self.download_cancel {
            cancel.store(true, Ordering::SeqCst);
        }
        if let Some(cancel) = &self.generation_cancel {
            cancel.store(true, Ordering::SeqCst);
        }
        // Temporary previews are not a gallery and are discarded on exit.
        let _ = fs::remove_dir_all(&self.temp_dir);
    }
}

enum GenerationFailure {
    Canceled,
    Failed(String),
}

fn run_generation(
    cli_path: &Path,
    model_path: &Path,
    output_path: &Path,
    prompt: &str,
    negative_prompt: &str,
    width: u32,
    height: u32,
    steps: u32,
    cfg_scale: f32,
    seed: i64,
    cancel: &AtomicBool,
) -> std::result::Result<(), GenerationFailure> {
    let mut command = Command::new(cli_path);
    command
        .current_dir(cli_path.parent().unwrap_or_else(|| Path::new(".")))
        .arg("-m")
        .arg(model_path)
        .arg("-p")
        .arg(prompt)
        .arg("-W")
        .arg(width.to_string())
        .arg("-H")
        .arg(height.to_string())
        .arg("--steps")
        .arg(steps.to_string())
        .arg("--cfg-scale")
        .arg(format!("{cfg_scale:.2}"))
        .arg("--sampling-method")
        .arg("euler_a")
        .arg("--seed")
        .arg(seed.to_string())
        .arg("-o")
        .arg(output_path)
        .stdout(Stdio::null())
        .stderr(Stdio::null());

    if !negative_prompt.is_empty() {
        command.arg("-n").arg(negative_prompt);
    }

    let mut child = command.spawn().map_err(|error| {
        GenerationFailure::Failed(format!("Не удалось запустить движок изображений: {error}"))
    })?;

    wait_for_generation(&mut child, output_path, cancel)
}

fn wait_for_generation(
    child: &mut Child,
    output_path: &Path,
    cancel: &AtomicBool,
) -> std::result::Result<(), GenerationFailure> {
    loop {
        if cancel.load(Ordering::SeqCst) {
            let _ = child.kill();
            let _ = child.wait();
            return Err(GenerationFailure::Canceled);
        }

        match child.try_wait() {
            Ok(Some(status)) if status.success() => {
                let valid_output = output_path.metadata()
                    .map(|metadata| metadata.is_file() && metadata.len() > 1024)
                    .unwrap_or(false);
                if valid_output {
                    return Ok(());
                }
                return Err(GenerationFailure::Failed(
                    "Движок завершился, но файл изображения не появился. Проверьте модель и runtime.".to_owned()
                ));
            }
            Ok(Some(status)) => {
                return Err(GenerationFailure::Failed(format!(
                    "Движок завершился с кодом {status}. Попробуйте CPU-режим или уменьшите разрешение."
                )));
            }
            Ok(None) => thread::sleep(Duration::from_millis(250)),
            Err(error) => {
                let _ = child.kill();
                let _ = child.wait();
                return Err(GenerationFailure::Failed(format!(
                    "Не удалось проверить процесс генерации: {error}"
                )));
            }
        }
    }
}

fn sha256_file(path: &Path) -> Result<String> {
    let mut file = File::open(path)?;
    let mut hasher = Sha256::new();
    let mut buffer = vec![0_u8; 1024 * 1024];
    loop {
        let read = file.read(&mut buffer)?;
        if read == 0 { break; }
        hasher.update(&buffer[..read]);
    }
    Ok(format!("{:x}", hasher.finalize()))
}

fn valid_content_range(header: Option<&str>, expected_start: u64) -> bool {
    let Some(value) = header else { return false; };
    let Some(range) = value.strip_prefix("bytes ") else { return false; };
    range.split('-').next()
        .and_then(|start| start.parse::<u64>().ok())
        == Some(expected_start)
}

fn download_sdxl(
    folder: &Path,
    tx: &Sender<ImageDownloadEvent>,
    cancel: &AtomicBool,
) -> Result<Option<PathBuf>> {
    fs::create_dir_all(folder)?;
    let target = folder.join(MODEL_FILE);
    let partial = folder.join(format!("{MODEL_FILE}.part"));

    if target.is_file() {
        if sha256_file(&target)?.eq_ignore_ascii_case(MODEL_SHA256) {
            return Ok(Some(target));
        }
        fs::remove_file(&target)?;
    }

    let mut existing = partial.metadata().map(|metadata| metadata.len()).unwrap_or(0);
    let client = reqwest::blocking::Client::builder()
        .user_agent("LocalMind/0.1")
        .connect_timeout(Duration::from_secs(30))
        .timeout(Duration::from_secs(60 * 60))
        .build()?;

    let mut response = {
        let mut request = client.get(MODEL_URL);
        if existing > 0 {
            request = request.header(reqwest::header::RANGE, format!("bytes={existing}-"));
        }
        request.send()?
    };

    if response.status() == reqwest::StatusCode::RANGE_NOT_SATISFIABLE && existing > 0 {
        drop(response);
        fs::remove_file(&partial)?;
        existing = 0;
        response = client.get(MODEL_URL).send()?;
    }
    if !response.status().is_success() {
        bail!("Сервер модели вернул HTTP {}", response.status());
    }

    let mut append = existing > 0 && response.status() == reqwest::StatusCode::PARTIAL_CONTENT;
    if append {
        let range = response.headers().get(reqwest::header::CONTENT_RANGE)
            .and_then(|value| value.to_str().ok());
        if !valid_content_range(range, existing) {
            drop(response);
            fs::remove_file(&partial)?;
            existing = 0;
            response = client.get(MODEL_URL).send()?;
            if !response.status().is_success() {
                bail!("Повторная загрузка вернула HTTP {}", response.status());
            }
            append = false;
        }
    }
    if response.status() == reqwest::StatusCode::PARTIAL_CONTENT && !append {
        bail!("Сервер вернул неполный ответ без корректного диапазона");
    }

    let total = response.content_length()
        .map(|length| length.saturating_add(if append { existing } else { 0 }))
        .or(Some(MODEL_APPROX_BYTES));
    let mut file = if append {
        fs::OpenOptions::new().append(true).open(&partial)?
    } else {
        File::create(&partial)?
    };
    let mut done = if append { existing } else { 0 };
    let mut last_reported = done;
    let mut buffer = vec![0_u8; 1024 * 1024];

    loop {
        if cancel.load(Ordering::SeqCst) {
            drop(file);
            // Keep the partial file so a later download can resume from this byte offset.
            return Ok(None);
        }
        let read = response.read(&mut buffer)?;
        if read == 0 { break; }
        file.write_all(&buffer[..read])?;
        done = done.saturating_add(read as u64);
        if done.saturating_sub(last_reported) >= PROGRESS_INTERVAL_BYTES {
            let _ = tx.send(ImageDownloadEvent::Progress(done, total));
            last_reported = done;
        }
    }

    file.sync_all()?;
    drop(file);
    if cancel.load(Ordering::SeqCst) {
        // Keep the partial file so a later download can resume from this byte offset.
        return Ok(None);
    }
    let _ = tx.send(ImageDownloadEvent::Progress(done, total));
    let _ = tx.send(ImageDownloadEvent::Verifying);

    let actual = sha256_file(&partial)?;
    if !actual.eq_ignore_ascii_case(MODEL_SHA256) {
        let _ = fs::remove_file(&partial);
        bail!("SHA-256 модели не совпадает. Файл повреждён или источник изменился.");
    }
    if target.exists() {
        fs::remove_file(&target)?;
    }
    fs::rename(&partial, &target)?;
    Ok(Some(target))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn checksum_uses_sha256() {
        let folder = std::env::temp_dir().join(format!(
            "localmind-image-hash-{}",
            uuid::Uuid::new_v4()
        ));
        fs::create_dir_all(&folder).expect("temporary folder");
        let file = folder.join("test.bin");
        fs::write(&file, b"hello").expect("write test file");
        assert_eq!(
            sha256_file(&file).expect("hash file"),
            "2cf24dba5fb0a30e26e83b2ac5b9e29e1b161e5c1fa7425e73043362938b9824"
        );
        let _ = fs::remove_dir_all(folder);
    }

    #[test]
    fn download_ranges_must_start_at_the_saved_offset() {
        assert!(valid_content_range(Some("bytes 100-199/1000"), 100));
        assert!(!valid_content_range(Some("bytes 99-199/1000"), 100));
        assert!(!valid_content_range(None, 100));
    }
}
