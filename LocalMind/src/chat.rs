use anyhow::{ensure, Context, Result};
use crate::database::Attachment;
use base64::Engine as _;
use calamine::{open_workbook_auto, Reader};
use serde_json::json;
use std::{
    fs,
    io::{Cursor, Read},
};
use std::{
    fs::{read_to_string, OpenOptions},
    net::TcpListener,
    path::{Path, PathBuf},
    process::{Child, Command, Stdio},
    sync::mpsc::{self, Receiver, RecvTimeoutError, Sender},
    thread,
    time::{Duration, Instant},
};
use sysinfo::System;

#[cfg(windows)]
fn hide_console(command: &mut Command) {
    use std::os::windows::process::CommandExt;
    const CREATE_NO_WINDOW: u32 = 0x0800_0000;
    command.creation_flags(CREATE_NO_WINDOW);
}

#[cfg(not(windows))]
fn hide_console(_command: &mut Command) {}

const MAX_FILE_BYTES: u64 = 25 * 1024 * 1024;
const MAX_IMAGE_BYTES: u64 = 15 * 1024 * 1024;
const MAX_TEXT_PER_FILE: usize = 90_000;
const MAX_TOTAL_TEXT: usize = 240_000;
const MAX_IMAGE_EDGE: u32 = 2048;

fn safe_file_name(input: &str) -> Result<String> {
    let name = std::path::Path::new(input)
        .file_name().and_then(|value| value.to_str()).unwrap_or("").trim();
    ensure!(!name.is_empty(), "The file has no valid name");
    Ok(name.to_owned())
}

fn attachment_extension(name: &str) -> Result<String> {
    let ext = std::path::Path::new(name).extension()
        .and_then(|value| value.to_str()).unwrap_or("").to_ascii_lowercase();
    ensure!(
        matches!(ext.as_str(), "png" | "jpg" | "jpeg" | "webp" | "pdf" | "docx" | "txt" | "xlsx" | "csv"),
        "Unsupported file type: .{ext}"
    );
    Ok(ext)
}

fn attachment_kind(ext: &str) -> &'static str {
    match ext {
        "png" | "jpg" | "jpeg" | "webp" => "image",
        "xlsx" | "csv" => "spreadsheet",
        _ => "document",
    }
}

fn attachment_mime(ext: &str) -> &'static str {
    match ext {
        "png" => "image/png",
        "jpg" | "jpeg" => "image/jpeg",
        "webp" => "image/webp",
        "pdf" => "application/pdf",
        "docx" => "application/vnd.openxmlformats-officedocument.wordprocessingml.document",
        "txt" => "text/plain",
        "xlsx" => "application/vnd.openxmlformats-officedocument.spreadsheetml.sheet",
        "csv" => "text/csv",
        _ => "application/octet-stream",
    }
}

fn store_attachment(file_name: &str, bytes: &[u8], folder: &std::path::Path) -> Result<Attachment> {
    let file_name = safe_file_name(file_name)?;
    let ext = attachment_extension(&file_name)?;
    ensure!(!bytes.is_empty(), "The selected file is empty");
    ensure!(bytes.len() as u64 <= MAX_FILE_BYTES, "The file exceeds the 25 MB limit");
    if attachment_kind(&ext) == "image" {
        ensure!(bytes.len() as u64 <= MAX_IMAGE_BYTES, "An image exceeds the 15 MB limit");
    }
    fs::create_dir_all(folder)?;
    let path = folder.join(format!("{}.{}", uuid::Uuid::new_v4(), ext));
    fs::write(&path, bytes).with_context(|| format!("Could not store {file_name}"))?;
    Ok(Attachment {
        file_name,
        path: path.to_string_lossy().into_owned(),
        mime_type: attachment_mime(&ext).to_owned(),
        kind: attachment_kind(&ext).to_owned(),
    })
}

pub fn import_file(source: &std::path::Path, folder: &std::path::Path) -> Result<Attachment> {
    let file_name = safe_file_name(source.file_name().and_then(|value| value.to_str()).unwrap_or(""))?;
    let metadata = fs::metadata(source).with_context(|| format!("Could not read {}", source.display()))?;
    ensure!(metadata.is_file(), "Only individual files can be attached");
    ensure!(metadata.len() > 0, "The selected file is empty");
    ensure!(metadata.len() <= MAX_FILE_BYTES, "The file exceeds the 25 MB limit");
    let ext = attachment_extension(&file_name)?;
    if attachment_kind(&ext) == "image" {
        ensure!(metadata.len() <= MAX_IMAGE_BYTES, "An image exceeds the 15 MB limit");
    }
    store_attachment(&file_name, &fs::read(source)?, folder)
}

pub fn import_bytes(file_name: &str, bytes: &[u8], folder: &std::path::Path) -> Result<Attachment> {
    store_attachment(file_name, bytes, folder)
}

fn extract_attachment_text(path: &std::path::Path, file_name: &str) -> Result<String> {
    let ext = attachment_extension(file_name)?;
    match ext.as_str() {
        "txt" => Ok(String::from_utf8_lossy(&fs::read(path)?).into_owned()),
        "pdf" => {
            let bytes = fs::read(path)?;
            pdf_extract::extract_text_from_mem(&bytes)
                .with_context(|| format!("Could not extract text from PDF {file_name}"))
        }
        "docx" => {
            let bytes = fs::read(path)?;
            let mut archive = zip::ZipArchive::new(Cursor::new(bytes))
                .with_context(|| format!("Could not open DOCX {file_name}"))?;
            let mut document = archive.by_name("word/document.xml")
                .with_context(|| format!("DOCX has no word/document.xml: {file_name}"))?;
            let mut xml = String::new();
            document.read_to_string(&mut xml)?;
            let document = roxmltree::Document::parse(&xml)
                .with_context(|| format!("Could not parse DOCX text in {file_name}"))?;
            Ok(document.descendants()
                .filter(|node| node.is_element() && node.tag_name().name() == "t")
                .filter_map(|node| node.text())
                .collect::<Vec<_>>().join(""))
        }
        "csv" => {
            let bytes = fs::read(path)?;
            let mut reader = csv::ReaderBuilder::new().has_headers(false).from_reader(bytes.as_slice());
            let mut output = String::new();
            for record in reader.records().take(10_000) {
                output.push_str(&record?.iter().collect::<Vec<_>>().join("\t"));
                output.push('\n');
                if output.len() >= MAX_TEXT_PER_FILE { break; }
            }
            Ok(output)
        }
        "xlsx" => {
            let mut workbook = open_workbook_auto(path)
                .with_context(|| format!("Could not open spreadsheet {file_name}"))?;
            let sheet_names = workbook.sheet_names().to_owned();
            let mut output = String::new();
            for sheet_name in sheet_names {
                output.push_str(&format!("\n[Sheet: {sheet_name}]\n"));
                let range = workbook.worksheet_range(&sheet_name)
                    .with_context(|| format!("Could not read sheet {sheet_name}"))?;
                for row in range.rows().take(10_000) {
                    let cells = row.iter().map(ToString::to_string).collect::<Vec<_>>();
                    output.push_str(&cells.join("\t"));
                    output.push('\n');
                    if output.len() >= MAX_TEXT_PER_FILE { break; }
                }
                if output.len() >= MAX_TEXT_PER_FILE { break; }
            }
            Ok(output)
        }
        _ => anyhow::bail!("Unsupported document type: .{ext}"),
    }
}

fn prepare_attachments(prompt: &str, attachments: &[Attachment]) -> Result<(String, Vec<String>)> {
    let mut prepared_prompt = if prompt.trim().is_empty() {
        "Please analyze the attached files.".to_owned()
    } else { prompt.to_owned() };
    let mut images = Vec::new();
    let mut total_text = 0usize;

    for attachment in attachments {
        let path = std::path::PathBuf::from(&attachment.path);
        ensure!(path.is_file(), "Attached file is missing: {}", attachment.file_name);
        if attachment.kind == "image" {
            let bytes = fs::read(&path)?;
            ensure!(bytes.len() as u64 <= MAX_IMAGE_BYTES, "Image is larger than 15 MB");
            let (width, height) = image::ImageReader::new(Cursor::new(&bytes))
                .with_guessed_format()
                .context("Could not identify the attached image format")?
                .into_dimensions()
                .context("Could not read image dimensions")?;
            ensure!(width <= 12_000 && height <= 12_000, "Image dimensions are too large");
            let decoded = image::load_from_memory(&bytes)?;
            let resized = if width > MAX_IMAGE_EDGE || height > MAX_IMAGE_EDGE {
                decoded.thumbnail(MAX_IMAGE_EDGE, MAX_IMAGE_EDGE)
            } else { decoded };
            let mut png = Cursor::new(Vec::new());
            resized.write_to(&mut png, image::ImageFormat::Png)?;
            let encoded = base64::engine::general_purpose::STANDARD.encode(png.into_inner());
            images.push(format!("data:image/png;base64,{encoded}"));
        } else {
            let text = extract_attachment_text(&path, &attachment.file_name)?;
            let remaining = MAX_TOTAL_TEXT.saturating_sub(total_text);
            if remaining == 0 { break; }
            let capped: String = text.chars().take(MAX_TEXT_PER_FILE.min(remaining)).collect();
            total_text += capped.len();
            prepared_prompt.push_str(&format!(
                "\n\n--- Attached file: {} ---\n{}",
                attachment.file_name, capped
            ));
        }
    }
    Ok((prepared_prompt, images))
}

#[cfg(test)]
mod attachment_tests {
    use super::*;

    #[test]
    fn supported_attachment_types_are_explicit() {
        assert!(attachment_extension("photo.webp").is_ok());
        assert!(attachment_extension("notes.txt").is_ok());
        assert!(attachment_extension("book.docx").is_ok());
        assert!(attachment_extension("table.xlsx").is_ok());
        assert!(attachment_extension("archive.exe").is_err());
    }

    #[test]
    fn image_document_and_spreadsheet_kinds_are_separated() {
        assert_eq!(attachment_kind("png"), "image");
        assert_eq!(attachment_kind("pdf"), "document");
        assert_eq!(attachment_kind("xlsx"), "spreadsheet");
    }
}

#[derive(Debug)]
pub enum EngineReply {
    Answer(String),
    StartError(String),
    GenerationError(String),
}

pub enum EngineCommand {
    Unload,
    Ask {
        runtime: PathBuf,
        model: PathBuf,
        mmproj: Option<PathBuf>,
        prompt: String,
        attachments: Vec<Attachment>,
        reply: Sender<EngineReply>,
    },
}

/// A single worker owns llama-server for the whole application lifetime.
/// Reusing the process avoids paying the model-load cost for every message.
pub fn spawn_engine_worker() -> Sender<EngineCommand> {
    let (tx, rx): (Sender<EngineCommand>, Receiver<EngineCommand>) = mpsc::channel();

    thread::spawn(move || {
        let mut engine = LocalEngine::new();
        let mut loaded_model: Option<(PathBuf, Option<PathBuf>)> = None;
        let mut last_activity = Instant::now();
        let mut idle_unload_after = Duration::from_secs(300);

        loop {
            let command = match rx.recv_timeout(Duration::from_secs(10)) {
                Ok(command) => command,
                Err(RecvTimeoutError::Timeout) => {
                    if loaded_model.is_some() && last_activity.elapsed() >= idle_unload_after {
                        engine.stop();
                        loaded_model = None;
                    }
                    continue;
                }
                Err(RecvTimeoutError::Disconnected) => break,
            };

            match command {
                EngineCommand::Unload => {
                    engine.stop();
                    loaded_model = None;
                    last_activity = Instant::now();
                }
                EngineCommand::Ask { runtime, model, mmproj, prompt, attachments, reply } => {
                    let (prepared_prompt, images) = match prepare_attachments(&prompt, &attachments) {
                        Ok(prepared) => prepared,
                        Err(error) => {
                            let _ = reply.send(EngineReply::GenerationError(format!("{error:#}")));
                            last_activity = Instant::now();
                            continue;
                        }
                    };

                    let model_key = (model.clone(), mmproj.clone());
                    if loaded_model.as_ref() != Some(&model_key) || !engine.is_running() {
                        engine.stop();

                        match engine.start(&runtime, &model, mmproj.as_deref()) {
                            Ok(()) => {
                                loaded_model = Some(model_key);

                                // Reclaim memory sooner on small systems. Larger PCs
                                // keep the model warm longer to avoid repeated reloads.
                                let mut system = System::new();
                                system.refresh_memory();
                                idle_unload_after = if system.total_memory() < 8 * 1024_u64.pow(3) {
                                    Duration::from_secs(120)
                                } else {
                                    Duration::from_secs(300)
                                };
                            }
                            Err(error) => {
                                engine.stop();
                                loaded_model = None;
                                let _ = reply.send(EngineReply::StartError(format!("{error:#}")));
                                last_activity = Instant::now();
                                continue;
                            }
                        }
                    }

                    let result = match engine.ask(&prepared_prompt, &images) {
                        Ok(answer) => EngineReply::Answer(answer),
                        Err(error) => {
                            engine.stop();
                            loaded_model = None;
                            EngineReply::GenerationError(format!("{error:#}"))
                        }
                    };

                    last_activity = Instant::now();
                    let _ = reply.send(result);
                }
            }
        }

        engine.stop();
    });

    tx
}

pub struct LocalEngine {
    child: Option<Child>,
    base: String,
    client: reqwest::blocking::Client,
}

impl LocalEngine {
    pub fn new() -> Self {
        let client = reqwest::blocking::Client::builder()
            .connect_timeout(Duration::from_secs(10))
            .timeout(Duration::from_secs(600))
            .build()
            .unwrap_or_else(|_| reqwest::blocking::Client::new());

        Self {
            child: None,
            base: String::new(),
            client,
        }
    }

    pub fn is_running(&mut self) -> bool {
        let running = self.child.as_mut()
            .and_then(|child| child.try_wait().ok())
            .map(|status| status.is_none())
            .unwrap_or(false);

        if !running {
            self.stop();
        }

        running
    }

    pub fn start(&mut self, runtime: &Path, model: &Path, mmproj: Option<&Path>) -> Result<()> {
        self.stop();

        let mut nvidia_check = Command::new("nvidia-smi");
        nvidia_check.arg("-L");
        hide_console(&mut nvidia_check);
        let has_nvidia = nvidia_check
            .output()
            .map(|output| output.status.success())
            .unwrap_or(false);

        // Prefer CUDA on NVIDIA systems. If CUDA cannot initialize or fit the
        // available VRAM, retry with the bundled CPU backend automatically.
        let mut candidates: Vec<(PathBuf, bool)> = Vec::new();

        if has_nvidia {
            candidates.push((runtime.join("cuda").join("llama-server.exe"), true));
        }

        candidates.push((runtime.join("cpu").join("llama-server.exe"), false));

        // Compatibility with older packages that stored the server at runtime root.
        candidates.push((runtime.join("llama-server.exe"), has_nvidia));

        let mut errors = Vec::new();

        for (exe, use_cuda) in candidates {
            if !exe.exists() {
                continue;
            }

            self.stop();

            match self.start_candidate(&exe, model, mmproj, use_cuda) {
                Ok(()) => return Ok(()),
                Err(error) => {
                    errors.push(format!("{}: {error:#}", exe.display()));
                    // A failed readiness check must never leave a server running.
                    self.stop();
                }
            }
        }

        if errors.is_empty() {
            anyhow::bail!(
                "llama-server.exe was not found. Expected runtime\\cpu\\llama-server.exe and runtime\\cuda\\llama-server.exe."
            );
        }

        anyhow::bail!(
            "Could not start the local inference engine. Attempts:\n{}",
            errors.join("\n\n")
        )
    }

    fn start_candidate(&mut self, exe: &Path, model: &Path, mmproj: Option<&Path>, use_cuda: bool) -> Result<()> {
        let runtime_dir = exe.parent().unwrap_or_else(|| Path::new("."));
        let log_path = runtime_dir.join("llama-server.log");

        let log = OpenOptions::new()
            .create(true)
            .truncate(true)
            .write(true)
            .open(&log_path)
            .with_context(|| format!("Could not create log file {}", log_path.display()))?;

        let stdout = log.try_clone().context("Could not clone log handle for stdout")?;

        let mut system = System::new();
        system.refresh_memory();

        let available_ram_bytes = system.available_memory();
        let available_ram_gb = available_ram_bytes as f64 / 1024_f64.powi(3);
        let model_size_gb = model.metadata()
            .map(|metadata| metadata.len() as f64 / 1e9)
            .unwrap_or(0.0);

        let logical_cores = std::thread::available_parallelism()
            .map(|count| count.get())
            .unwrap_or(2);

        // Leave at least one logical core for Windows and the UI. Batch
        // processing uses no more than eight threads to avoid oversubscription.
        let threads = logical_cores.saturating_sub(1).clamp(1, 8);
        let threads_batch = logical_cores.clamp(1, 8);

        // Smaller batches reduce temporary RAM/VRAM allocations. This is often
        // more important for weak PCs than maximizing prompt-ingestion speed.
        let (batch, ubatch) = if available_ram_gb < 2.5 {
            (64, 32)
        } else if available_ram_gb < 4.5 {
            (128, 64)
        } else if available_ram_gb < 7.0 {
            (256, 128)
        } else {
            (512, 256)
        };

        let listener = TcpListener::bind("127.0.0.1:0")
            .context("Could not allocate a local port for llama-server")?;
        let port = listener.local_addr()?.port();
        drop(listener);

        self.base = format!("http://127.0.0.1:{port}");

        let mut command = Command::new(exe);
        hide_console(&mut command);
        command
            .arg("-m").arg(model)
            .arg("--host").arg("127.0.0.1")
            .arg("--port").arg(port.to_string())
            .arg("-np").arg("1")
            .arg("-t").arg(threads.to_string())
            .arg("-tb").arg(threads_batch.to_string())
            .arg("-b").arg(batch.to_string())
            .arg("-ub").arg(ubatch.to_string())
            // Q8 KV cache uses substantially less memory than the default F16
            // cache while retaining good quality for ordinary chat workloads.
            .arg("--cache-type-k").arg("q8_0")
            .arg("--cache-type-v").arg("q8_0")
            // Keep the desktop responsive while inference runs in the background.
            .arg("--prio").arg("-1");

        if let Some(projector) = mmproj {
            command.arg("--mmproj").arg(projector);
        }

        if use_cuda {
            // llama.cpp chooses how many layers fit in currently available VRAM.
            // A 1K minimum context lets 4 GB GPUs load models that would fail
            // with the upstream 4K fitting minimum.
            command.arg("--fit").arg("on").arg("--fit-ctx").arg("1024");
        } else {
            // Reserve RAM for Windows and the application before choosing context.
            // Large GGUF files on tight-memory systems get a smaller context.
            let tight_memory = model_size_gb > (available_ram_gb - 1.25).max(0.0);

            let context = if available_ram_gb < 2.5 {
                512
            } else if available_ram_gb < 4.5 || (tight_memory && available_ram_gb < 7.0) {
                1024
            } else if available_ram_gb < 7.0 || tight_memory {
                2048
            } else {
                4096
            };

            command.arg("-c").arg(context.to_string());
        }

        self.child = Some(command
            .stdin(Stdio::null())
            .stdout(Stdio::from(stdout))
            .stderr(Stdio::from(log))
            .spawn()
            .context("Could not start llama-server")?);

        for _ in 0..120 {
            if let Some(child) = self.child.as_mut() {
                if let Some(status) = child.try_wait().context("Could not check llama-server process")? {
                    let log_text = read_to_string(&log_path).unwrap_or_default();
                    anyhow::bail!(
                        "llama-server exited during startup ({status}). Log: {}\n{}",
                        log_path.display(),
                        log_text
                    );
                }
            }

            if let Ok(response) = self.client.get(format!("{}/health", self.base)).timeout(Duration::from_secs(3)).send() {
                if response.status().is_success() {
                    return Ok(());
                }
            }

            thread::sleep(Duration::from_secs(1));
        }

        let log_text = read_to_string(&log_path).unwrap_or_default();
        anyhow::bail!(
            "llama-server did not become ready within 120 seconds. Log: {}\n{}",
            log_path.display(),
            log_text
        )
    }

    pub fn ask(&self, prompt: &str, images: &[String]) -> Result<String> {
        let content = if images.is_empty() {
            serde_json::Value::String(prompt.to_owned())
        } else {
            let mut parts = vec![json!({"type": "text", "text": prompt})];
            for image_data_url in images {
                parts.push(json!({
                    "type": "image_url",
                    "image_url": {"url": image_data_url}
                }));
            }
            serde_json::Value::Array(parts)
        };

        let body = json!({
            "model": "local",
            "messages": [{"role": "user", "content": content}],
            "temperature": 0.7,
            "stream": false
        });

        let response = self.client
            .post(format!("{}/v1/chat/completions", self.base))
            .json(&body)
            .send()
            .context("Could not send request to llama-server")?;

        if !response.status().is_success() {
            let status = response.status();
            let details = response.text().unwrap_or_default();
            anyhow::bail!("llama-server returned HTTP {status}: {details}");
        }

        let value: serde_json::Value = response.json()
            .context("llama-server returned invalid JSON")?;

        Ok(value["choices"][0]["message"]["content"]
            .as_str()
            .unwrap_or("Empty model response")
            .to_string())
    }

    pub fn stop(&mut self) {
        if let Some(mut child) = self.child.take() {
            let _ = child.kill();
            let _ = child.wait();
        }
    }
}

impl Drop for LocalEngine {
    fn drop(&mut self) {
        self.stop();
    }
}
