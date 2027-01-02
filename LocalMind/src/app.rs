use crate::{
    catalog::{load_catalog, ModelFamily, ModelVariant},
    chat::{import_bytes, import_file, spawn_engine_worker, EngineCommand, EngineReply},
    database::{Attachment, Chat, Database, Message},
    hardware::{inspect, HardwareReport},
    image_studio::{ImageDownloadStatus, ImageStudioState},
    localization::{AppSettings, Language},
    models::{download_model, DownloadEvent},
};
use eframe::egui;
use std::{
    path::PathBuf,
    sync::mpsc::{self, Receiver, Sender},
};
use uuid::Uuid;

fn play_notification_sound() {
    // Play the bundled MP3 on a background thread so opening the audio
    // device never blocks the interface. Audio errors are intentionally silent.
    std::thread::spawn(|| {
        let Ok(stream) = rodio::OutputStreamBuilder::open_default_stream() else {
            return;
        };

        let sound = include_bytes!("../assets/hort_pop_message_001_53925.mp3");
        let cursor = std::io::Cursor::new(sound.as_slice());
        let Ok(decoder) = rodio::Decoder::try_from(cursor) else {
            return;
        };

        let sink = rodio::Sink::connect_new(stream.mixer());
        sink.set_volume(0.7);
        sink.append(decoder);
        sink.sleep_until_end();
    });
}

fn app_root() -> PathBuf {
    let exe_dir = std::env::current_exe()
        .ok()
        .and_then(|path| path.parent().map(PathBuf::from));
    let cwd = std::env::current_dir().unwrap_or_else(|_| PathBuf::from("."));

    if let Some(dir) = exe_dir {
        if dir.join("catalog").exists() {
            return dir;
        }
    }
    if cwd.join("catalog").exists() {
        return cwd;
    }

    std::env::current_exe()
        .ok()
        .and_then(|path| path.parent().map(PathBuf::from))
        .unwrap_or(cwd)
}

#[derive(PartialEq)]
enum Page {
    Chats,
    Tester,
    Settings,
    Catalog,
    ImageStudio,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum ModelBrand {
    ChatGpt,
    DeepSeek,
    Gemma,
    Llama,
    Qwen,
}

impl ModelBrand {
    // Keep the same left-to-right order as the supplied panel preview.
    const ALL: [Self; 5] = [
        Self::DeepSeek,
        Self::ChatGpt,
        Self::Qwen,
        Self::Gemma,
        Self::Llama,
    ];

    fn index(self) -> usize {
        match self {
            Self::DeepSeek => 0,
            Self::ChatGpt => 1,
            Self::Qwen => 2,
            Self::Gemma => 3,
            Self::Llama => 4,
        }
    }

    fn title(self) -> &'static str {
        match self {
            Self::ChatGpt => "ChatGPT",
            Self::DeepSeek => "DeepSeek",
            Self::Gemma => "Gemma",
            Self::Llama => "Llama",
            Self::Qwen => "Qwen",
        }
    }

    fn family_ids(self) -> &'static [&'static str] {
        match self {
            Self::ChatGpt => &[],
            Self::DeepSeek => &["deepseek_r1"],
            Self::Gemma => &["gemma3"],
            Self::Llama => &["llama32"],
            Self::Qwen => &["qwen3", "qwen25", "qwen25_coder"],
        }
    }
}

enum DownloadStatus {
    Idle,
    Preparing,
    Downloading,
    Verifying,
    Finished(String),
    Failed(String),
    Interrupted,
}

struct AttachmentDraft {
    metadata: Attachment,
    preview: Option<egui::TextureHandle>,
}

pub struct LocalMindApp {
    page: Page,
    db: Option<Database>,
    chats: Vec<Chat>,
    selected: Option<String>,
    messages: Vec<Message>,
    catalog: Vec<ModelFamily>,
    selected_model_brand: Option<ModelBrand>,
    model_cards_light: [Option<egui::TextureHandle>; 5],
    model_cards_dark: [Option<egui::TextureHandle>; 5],
    input: String,
    new_title: String,
    show_new: bool,
    hardware: Option<HardwareReport>,
    hardware_rx: Option<Receiver<HardwareReport>>,
    dark: bool,
    language: Language,
    settings_path: PathBuf,
    model_dir: PathBuf,
    attachment_dir: PathBuf,
    draft_attachments: Vec<AttachmentDraft>,
    download_rx: Option<Receiver<DownloadEvent>>,
    download_status: DownloadStatus,
    download_done: u64,
    download_total: Option<u64>,
    notice: String,
    pending_reply: Option<(Receiver<EngineReply>, String)>,
    engine_tx: Sender<EngineCommand>,
    logo_dark: Option<egui::TextureHandle>,
    logo_light: Option<egui::TextureHandle>,
    show_clear_dialog: bool,
    confirm_clear_all: bool,
    image_studio: ImageStudioState,
}

impl LocalMindApp {
    fn load_model_ui_texture(
        ctx: &egui::Context,
        name: &str,
        bytes: &[u8],
    ) -> Option<egui::TextureHandle> {
        // Decode the supplied PNG as-is. No recoloring, cropping, or resizing.
        let rgba = image::load_from_memory(bytes).ok()?.into_rgba8();
        let size = [rgba.width() as usize, rgba.height() as usize];
        let image = egui::ColorImage::from_rgba_unmultiplied(size, rgba.as_raw());
        Some(ctx.load_texture(name, image, egui::TextureOptions::LINEAR))
    }

    fn install_system_font_fallbacks(ctx: &egui::Context) {
        // Windows often installs CJK and Indic fonts as optional language
        // components. Register available TTF/OTF files as fallback glyph
        // sources so translated labels do not turn into empty squares.
        let mut roots = Vec::new();
        if let Some(windows) = std::env::var_os("WINDIR") {
            roots.push(PathBuf::from(windows).join("Fonts"));
        }
        if let Some(local) = std::env::var_os("LOCALAPPDATA") {
            roots.push(PathBuf::from(local).join("Microsoft/Windows/Fonts"));
        }

        let font_candidates: [(&str, &[&str]); 5] = [
            ("localmind_cjk_sc", &[
                "NotoSansSC-Regular.ttf", "NotoSansSC-VF.ttf",
                "msyh.ttf", "Deng.ttf",
            ]),
            ("localmind_cjk_jp", &[
                "NotoSansJP-Regular.ttf", "NotoSansJP-VF.ttf",
                "YuGothR.ttf", "meiryo.ttf",
            ]),
            ("localmind_cjk_kr", &[
                "NotoSansKR-Regular.ttf", "NotoSansKR-VF.ttf",
                "malgun.ttf",
            ]),
            ("localmind_devanagari", &[
                "NotoSansDevanagari-Regular.ttf",
                "NotoSansDevanagariUI-Regular.ttf", "Nirmala.ttf",
            ]),
            ("localmind_thai", &[
                "NotoSansThai-Regular.ttf", "LeelawUI.ttf",
            ]),
        ];

        let mut definitions = egui::FontDefinitions::default();
        let mut loaded_names = Vec::new();

        for (font_name, candidates) in font_candidates {
            let mut font_bytes = None;

            'roots: for root in &roots {
                for candidate in candidates {
                    let path = root.join(candidate);
                    if let Ok(bytes) = std::fs::read(&path) {
                        font_bytes = Some(bytes);
                        break 'roots;
                    }
                }
            }

            if let Some(bytes) = font_bytes {
                definitions.font_data.insert(
                    font_name.to_owned(),
                    egui::FontData::from_owned(bytes).into(),
                );
                loaded_names.push(font_name.to_owned());
            }
        }

        for family in [egui::FontFamily::Proportional, egui::FontFamily::Monospace] {
            if let Some(fallbacks) = definitions.families.get_mut(&family) {
                fallbacks.extend(loaded_names.iter().cloned());
            }
        }

        ctx.set_fonts(definitions);
    }

    pub fn new(cc: &eframe::CreationContext<'_>) -> Self {
        Self::install_system_font_fallbacks(&cc.egui_ctx);
        let data = dirs::data_local_dir()
            .unwrap_or_else(|| PathBuf::from("."))
            .join("LocalMind");
        let _ = std::fs::create_dir_all(&data);

        let settings_path = data.join("settings.json");
        let settings = AppSettings::load(&settings_path);
        let db = Database::open(&data.join("localmind.sqlite")).ok();
        let chats = db.as_ref().and_then(|database| database.chats().ok()).unwrap_or_default();
        let catalog = load_catalog(&app_root().join("catalog").join("models.json"))
            .unwrap_or_default();

        // Use the ten ready-made transparent PNG cards exactly as supplied.
        // W = light theme, B = dark theme; array order matches ModelBrand::ALL.
        let model_cards_light: [Option<egui::TextureHandle>; 5] = [
            Self::load_model_ui_texture(&cc.egui_ctx, "model-card-light-deepseek", include_bytes!("../../uploads/Model/DeepSeek_w.png")),
            Self::load_model_ui_texture(&cc.egui_ctx, "model-card-light-gpt", include_bytes!("../../uploads/Model/GPT_W.png")),
            Self::load_model_ui_texture(&cc.egui_ctx, "model-card-light-qwen", include_bytes!("../../uploads/Model/QWEN_W.png")),
            Self::load_model_ui_texture(&cc.egui_ctx, "model-card-light-gemma", include_bytes!("../../uploads/Model/Gemma_W.png")),
            Self::load_model_ui_texture(&cc.egui_ctx, "model-card-light-llama", include_bytes!("../../uploads/Model/Liama_W.png")),
        ];

        let model_cards_dark: [Option<egui::TextureHandle>; 5] = [
            Self::load_model_ui_texture(&cc.egui_ctx, "model-card-dark-deepseek", include_bytes!("../../uploads/Model/DeepSeek_B.png")),
            Self::load_model_ui_texture(&cc.egui_ctx, "model-card-dark-gpt", include_bytes!("../../uploads/Model/GPT_B.png")),
            Self::load_model_ui_texture(&cc.egui_ctx, "model-card-dark-qwen", include_bytes!("../../uploads/Model/Qwen_B.png")),
            Self::load_model_ui_texture(&cc.egui_ctx, "model-card-dark-gemma", include_bytes!("../../uploads/Model/Gemma_B.png")),
            Self::load_model_ui_texture(&cc.egui_ctx, "model-card-dark-llama", include_bytes!("../../uploads/Model/Liama_B.png")),
        ];

        let model_dir = data.join("models");
        let _ = std::fs::create_dir_all(&model_dir);
        let attachment_dir = data.join("attachments");
        let _ = std::fs::create_dir_all(&attachment_dir);
        let image_studio = ImageStudioState::new(&data);
        let engine_tx = spawn_engine_worker();
        let logo_dark = Self::load_team_logo(
            &cc.egui_ctx,
            "k-and-m-dark-logo",
            include_bytes!("../assets/k-and-m-dark.png"),
            [0, 0, 0],
        );
        let logo_light = Self::load_team_logo(
            &cc.egui_ctx,
            "k-and-m-light-logo",
            include_bytes!("../assets/k-and-m-light.png"),
            [255, 255, 255],
        );

        // Start on the PC tester and inspect hardware in the background so
        // startup remains responsive on low-end computers.
        let (hardware_tx, hardware_rx) = mpsc::channel();
        std::thread::spawn(move || {
            let _ = hardware_tx.send(inspect());
        });

        let app = Self {
            page: Page::Tester,
            db,
            chats,
            selected: None,
            messages: Vec::new(),
            catalog,
            selected_model_brand: None,
            model_cards_light,
            model_cards_dark,
            input: String::new(),
            new_title: settings.language.text("new_chat").to_owned(),
            show_new: false,
            hardware: None,
            hardware_rx: Some(hardware_rx),
            dark: settings.dark,
            language: settings.language,
            settings_path,
            model_dir,
            attachment_dir,
            draft_attachments: Vec::new(),
            download_rx: None,
            download_status: DownloadStatus::Idle,
            download_done: 0,
            download_total: None,
            notice: String::new(),
            pending_reply: None,
            engine_tx,
            logo_dark,
            logo_light,
            show_clear_dialog: false,
            confirm_clear_all: false,
            image_studio,
        };

        app.apply_theme(&cc.egui_ctx);
        app
    }

    fn load_team_logo(
        ctx: &egui::Context,
        name: &str,
        bytes: &[u8],
        background: [u8; 3],
    ) -> Option<egui::TextureHandle> {
        let mut rgba = image::load_from_memory(bytes).ok()?.into_rgba8();

        // The supplied artwork has a solid theme-colored background. Make
        // only that exact background transparent so the logo blends into
        // egui's current panel color without altering its pixel-art edges.
        for pixel in rgba.pixels_mut() {
            if pixel[0] == background[0]
                && pixel[1] == background[1]
                && pixel[2] == background[2]
            {
                pixel[3] = 0;
            }
        }

        let size = [rgba.width() as usize, rgba.height() as usize];
        let image = egui::ColorImage::from_rgba_unmultiplied(size, rgba.as_raw());
        Some(ctx.load_texture(name, image, egui::TextureOptions::NEAREST))
    }

    fn tr(&self, key: &str) -> &'static str {
        self.language.text(key)
    }

    fn apply_theme(&self, ctx: &egui::Context) {
        ctx.set_visuals(if self.dark {
            egui::Visuals::dark()
        } else {
            egui::Visuals::light()
        });
    }

    fn persist_settings(&mut self) {
        let settings = AppSettings {
            language: self.language,
            dark: self.dark,
        };

        if let Err(error) = settings.save(&self.settings_path) {
            self.notice = format!("{}: {error}", self.tr("settings_save_error"));
        }
    }

    fn refresh_chats(&mut self) {
        self.chats = self.db.as_ref()
            .and_then(|database| database.chats().ok())
            .unwrap_or_default();
    }

    fn select(&mut self, id: String) {
        self.selected = Some(id.clone());
        self.messages = self.db.as_ref()
            .and_then(|database| database.messages(&id).ok())
            .unwrap_or_default();
    }

    fn create_chat(&mut self, model: String) {
        let id = Uuid::new_v4().to_string();
        let title = if self.new_title.trim().is_empty() {
            self.tr("new_chat")
        } else {
            self.new_title.trim()
        }.to_owned();

        if let Some(database) = &self.db {
            if database.create_chat(&id, &title, &model).is_ok() {
                self.refresh_chats();
                self.select(id);
            }
        }
    }

    fn add_attachment_path(&mut self, path: &std::path::Path, ctx: &egui::Context) {
        if self.draft_attachments.len() >= 8 {
            self.notice = if self.language == Language::Russian {
                "Можно прикрепить не более 8 файлов.".into()
            } else { "You can attach up to 8 files.".into() };
            return;
        }
        match import_file(path, &self.attachment_dir) {
            Ok(metadata) => self.add_imported_attachment(metadata, ctx),
            Err(error) => self.notice = format!("{}: {error}", if self.language == Language::Russian { "Ошибка вложения" } else { "Attachment error" }),
        }
    }

    fn add_attachment_bytes(&mut self, file_name: &str, bytes: &[u8], ctx: &egui::Context) {
        if self.draft_attachments.len() >= 8 {
            self.notice = if self.language == Language::Russian {
                "Можно прикрепить не более 8 файлов.".into()
            } else { "You can attach up to 8 files.".into() };
            return;
        }
        match import_bytes(file_name, bytes, &self.attachment_dir) {
            Ok(metadata) => self.add_imported_attachment(metadata, ctx),
            Err(error) => self.notice = format!("{}: {error}", if self.language == Language::Russian { "Ошибка вложения" } else { "Attachment error" }),
        }
    }

    fn add_imported_attachment(&mut self, metadata: Attachment, ctx: &egui::Context) {
        let preview = if metadata.kind == "image" {
            std::fs::read(&metadata.path).ok()
                .and_then(|bytes| image::load_from_memory(&bytes).ok())
                .map(|decoded| {
                    let thumbnail = decoded.thumbnail(160, 120).to_rgba8();
                    let size = [thumbnail.width() as usize, thumbnail.height() as usize];
                    let color_image = egui::ColorImage::from_rgba_unmultiplied(size, thumbnail.as_raw());
                    ctx.load_texture(
                        format!("attachment-preview-{}", Uuid::new_v4()),
                        color_image,
                        egui::TextureOptions::LINEAR,
                    )
                })
        } else { None };
        self.draft_attachments.push(AttachmentDraft { metadata, preview });
        self.notice.clear();
    }

    fn send(&mut self) {
        if self.pending_reply.is_some() {
            return;
        }

        let prompt = self.input.trim().to_owned();
        if prompt.is_empty() && self.draft_attachments.is_empty() {
            return;
        }

        let Some(id) = self.selected.clone() else {
            return;
        };
        let Some(chat) = self.chats.iter().find(|chat| chat.id == id).cloned() else {
            return;
        };
        let Some(model) = self.catalog.iter()
            .flat_map(|family| family.variants.iter())
            .find(|model| model.id == chat.model_id)
            .cloned()
        else {
            self.notice = self.tr("model_missing").to_owned();
            return;
        };

        let model_path = self.model_dir.join(&model.filename);
        if !crate::models::is_model_file_ready(&model_path) {
            self.notice = self.tr("download_model_first").to_owned();
            return;
        }

        let attachments: Vec<Attachment> = self.draft_attachments.iter()
            .map(|item| item.metadata.clone())
            .collect();
        let has_images = attachments.iter().any(|attachment| attachment.kind == "image");
        let mmproj_path = if has_images {
            let Some(projector) = &model.mmproj else {
                self.notice = if self.language == Language::Russian {
                    "Эта модель не поддерживает анализ изображений. Выберите Gemma 3 4B IT."
                } else { "This model cannot analyze images. Select Gemma 3 4B IT." }.to_owned();
                return;
            };
            let path = self.model_dir.join(&projector.filename);
            if !path.is_file() {
                self.notice = if self.language == Language::Russian {
                    "Сначала скачайте модуль Vision в каталоге моделей."
                } else { "Download the Vision module from the model catalogue first." }.to_owned();
                self.page = Page::Catalog;
                return;
            }
            Some(path)
        } else { None };

        let outgoing_prompt = if prompt.is_empty() {
            if self.language == Language::Russian { "Проанализируй прикреплённые файлы." } else { "Please analyze the attached files." }.to_owned()
        } else { prompt.clone() };

        let (tx, rx) = mpsc::channel();
        let runtime = app_root().join("runtime");
        if self.engine_tx.send(EngineCommand::Ask {
            runtime,
            model: model_path,
            mmproj: mmproj_path,
            prompt: outgoing_prompt,
            attachments: attachments.clone(),
            reply: tx,
        }).is_err() {
            self.notice = self.tr("engine_closed").to_owned();
            return;
        }

        let display_content = if prompt.is_empty() {
            if self.language == Language::Russian { "Проанализируй прикреплённые файлы." } else { "Please analyze the attached files." }.to_owned()
        } else { prompt };
        if let Some(database) = &self.db {
            if let Ok(message_id) = database.add_message(&id, "user", &display_content) {
                for attachment in &attachments {
                    if let Err(error) = database.add_attachment(message_id, attachment) {
                        self.notice = format!("Attachment metadata could not be saved: {error}");
                    }
                }
            }
        }
        self.messages.push(Message {
            role: "user".into(),
            content: display_content,
            attachments,
        });
        self.draft_attachments.clear();
        self.input.clear();

        self.pending_reply = Some((rx, id));
        self.notice = self.tr("request_sent").to_owned();
    }

    fn download_status_text(&self) -> String {
        match &self.download_status {
            DownloadStatus::Idle => self.tr("download_idle").to_owned(),
            DownloadStatus::Preparing => self.tr("download_preparing").to_owned(),
            DownloadStatus::Downloading => self.tr("download_progress").to_owned(),
            DownloadStatus::Verifying => self.tr("download_verifying").to_owned(),
            DownloadStatus::Finished(path) => {
                format!("{}: {path}", self.tr("download_finished"))
            }
            DownloadStatus::Failed(error) => {
                format!("{}: {error}", self.tr("download_error"))
            }
            DownloadStatus::Interrupted => self.tr("download_interrupted").to_owned(),
        }
    }

    fn gpu_summary(&self, hardware: &HardwareReport) -> String {
        if !hardware.nvidia_smi_available {
            return self.tr("gpu_unavailable").to_owned();
        }

        match (hardware.total_vram_gb, hardware.free_vram_gb) {
            (Some(total), Some(free)) => format!(
                "{} • {} {:.1} GB, {} {:.1} GB",
                hardware.gpu_name,
                self.tr("vram_total"),
                total,
                self.tr("vram_free"),
                free
            ),
            (Some(total), None) => format!(
                "{} • {} {:.1} GB; {}",
                hardware.gpu_name,
                self.tr("vram_total"),
                total,
                self.tr("vram_free_unknown")
            ),
            _ => self.tr("gpu_unavailable").to_owned(),
        }
    }
}

impl eframe::App for LocalMindApp {
    fn update(&mut self, ctx: &egui::Context, _frame: &mut eframe::Frame) {
        self.image_studio.poll(ctx);
        let dropped_files = ctx.input(|input| input.raw.dropped_files.clone());
        for dropped in dropped_files {
            if let Some(path) = dropped.path {
                self.add_attachment_path(&path, ctx);
            } else if let Some(bytes) = dropped.bytes {
                self.add_attachment_bytes(&dropped.name, &bytes, ctx);
            }
        }

        let mut finished_reply = None;
        let mut reply_disconnected = false;

        if let Some((rx, id)) = &self.pending_reply {
            match rx.try_recv() {
                Ok(answer) => finished_reply = Some((id.clone(), answer)),
                Err(mpsc::TryRecvError::Disconnected) => reply_disconnected = true,
                Err(mpsc::TryRecvError::Empty) => {}
            }
        }

        if let Some((id, engine_reply)) = finished_reply {
            let is_new_answer = matches!(&engine_reply, EngineReply::Answer(_));
            let chat_is_visible = self.page == Page::Chats
                && self.selected.as_deref() == Some(id.as_str())
                && ctx.input(|input| input.focused);

            if is_new_answer && !chat_is_visible {
                play_notification_sound();
            }

            let answer = match engine_reply {
                EngineReply::Answer(answer) => answer,
                EngineReply::StartError(details) => {
                    format!("{}: {details}", self.tr("model_start_error"))
                }
                EngineReply::GenerationError(details) => {
                    format!("{}: {details}", self.tr("model_generation_error"))
                }
            };
            if let Some(database) = &self.db {
                let _ = database.add_message(&id, "assistant", &answer);
            }
            if self.selected.as_deref() == Some(&id) {
                self.messages.push(Message {
                    role: "assistant".into(),
                    content: answer,
                    attachments: Vec::new(),
                });
            }
            self.pending_reply = None;
            self.notice.clear();
        } else if reply_disconnected {
            self.pending_reply = None;
            self.notice = self.tr("engine_no_answer").to_owned();
        }

        let mut hardware_finished = None;
        let mut hardware_disconnected = false;

        if let Some(rx) = &self.hardware_rx {
            match rx.try_recv() {
                Ok(report) => hardware_finished = Some(report),
                Err(mpsc::TryRecvError::Disconnected) => hardware_disconnected = true,
                Err(mpsc::TryRecvError::Empty) => {}
            }
        }

        if let Some(report) = hardware_finished {
            self.hardware = Some(report);
            self.hardware_rx = None;
        } else if hardware_disconnected {
            self.hardware_rx = None;
            self.notice = self.tr("hardware_check_failed").to_owned();
        }

        let mut clear_download = false;
        if let Some(rx) = &self.download_rx {
            loop {
                match rx.try_recv() {
                    Ok(DownloadEvent::Progress(done, total)) => {
                        self.download_done = done;
                        self.download_total = total;
                        self.download_status = DownloadStatus::Downloading;
                    }
                    Ok(DownloadEvent::Verifying) => {
                        self.download_status = DownloadStatus::Verifying;
                    }
                    Ok(DownloadEvent::Finished(path)) => {
                        self.download_status = DownloadStatus::Finished(path.display().to_string());
                        clear_download = true;
                        break;
                    }
                    Ok(DownloadEvent::Failed(error)) => {
                        self.download_status = DownloadStatus::Failed(error);
                        clear_download = true;
                        break;
                    }
                    Err(mpsc::TryRecvError::Empty) => break,
                    Err(mpsc::TryRecvError::Disconnected) => {
                        self.download_status = DownloadStatus::Interrupted;
                        clear_download = true;
                        break;
                    }
                }
            }
        }
        if clear_download {
            self.download_rx = None;
        }

        egui::SidePanel::left("sidebar")
            .exact_width(220.0)
            .show(ctx, |ui| {
                ui.add_space(12.0);
                ui.heading("LocalMind");
                ui.add_space(16.0);

                if ui.selectable_label(
                    self.page == Page::Chats,
                    format!("💬  {}", self.tr("nav_chats")),
                ).clicked() {
                    self.page = Page::Chats;
                }
                if ui.selectable_label(
                    self.page == Page::Tester,
                    format!("⚙  {}", self.tr("nav_tester")),
                ).clicked() {
                    self.page = Page::Tester;
                }
                if ui.selectable_label(
                    self.page == Page::Catalog,
                    format!("＋  {}", self.tr("nav_catalog")),
                ).clicked() {
                    self.page = Page::Catalog;
                }
                if ui.selectable_label(
                    self.page == Page::ImageStudio,
                    if self.language == Language::Russian { "🖼  Генерация фото" } else { "🖼  Image Studio" },
                ).clicked() {
                    self.page = Page::ImageStudio;
                }
                if ui.selectable_label(
                    self.page == Page::Settings,
                    format!("⚙  {}", self.tr("nav_settings")),
                ).clicked() {
                    self.page = Page::Settings;
                }

                ui.separator();
                ui.label(self.tr("history"));

                for chat in self.chats.clone() {
                    ui.horizontal(|ui| {
                        if ui.selectable_label(
                            self.selected.as_deref() == Some(&chat.id),
                            &chat.title,
                        ).clicked() {
                            self.select(chat.id.clone());
                            self.page = Page::Chats;
                        }
                        if ui.small_button("×").clicked() {
                            if let Some(database) = &self.db {
                                if let Ok(messages) = database.messages(&chat.id) {
                                    for attachment in messages.into_iter().flat_map(|message| message.attachments) {
                                        let _ = std::fs::remove_file(attachment.path);
                                    }
                                }
                                let _ = database.delete_chat(&chat.id);
                            }
                            if self.selected.as_deref() == Some(&chat.id) {
                                self.selected = None;
                                self.messages.clear();
                            }
                            self.refresh_chats();
                        }
                    });
                }

                ui.with_layout(
                    egui::Layout::bottom_up(egui::Align::Min),
                    |ui| {
                        if ui.button(format!("＋ {}", self.tr("new_chat"))).clicked() {
                            self.show_new = true;
                        }
                        ui.label(self.tr("offline_local"));
                    },
                );
            });

        egui::CentralPanel::default().show(ctx, |ui| match self.page {
            Page::Chats => self.chat_page(ui),
            Page::Tester => self.tester_page(ui),
            Page::Catalog => self.catalog_page(ui, ctx),
            Page::ImageStudio => self.image_studio_page(ui, ctx),
            Page::Settings => self.settings_page(ui, ctx),
        });


        if self.show_clear_dialog {
            let mut open = true;
            egui::Window::new(if self.language == Language::Russian { "Очистка LocalMind" } else { "Clear LocalMind" })
                .open(&mut open).collapsible(false).resizable(false).show(ctx, |ui| {
                    ui.label(if self.language == Language::Russian { "Выберите, какие данные удалить:" } else { "Choose which data to delete:" });
                    ui.add_space(8.0);
                    if ui.button(if self.language == Language::Russian { "Очистить всё (включая модели)" } else { "Clear everything (including models)" }).clicked() {
                        self.confirm_clear_all = true;
                    }
                    if ui.button(if self.language == Language::Russian { "Очистить только память" } else { "Clear memory only" }).clicked() {
                        self.clear_local_memory();
                        self.show_clear_dialog = false;
                    }
                    if ui.button(if self.language == Language::Russian { "Отмена" } else { "Cancel" }).clicked() {
                        self.show_clear_dialog = false;
                    }
                });
            if !open { self.show_clear_dialog = false; }
        }
        if self.confirm_clear_all {
            let mut open = true;
            egui::Window::new(if self.language == Language::Russian { "Подтверждение очистки" } else { "Confirm cleanup" })
                .open(&mut open).collapsible(false).resizable(false).show(ctx, |ui| {
                    ui.colored_label(egui::Color32::RED, if self.language == Language::Russian {
                        "Все скачанные модели будут удалены без возможности восстановления."
                    } else { "All downloaded models will be permanently deleted." });
                    ui.horizontal(|ui| {
                        if ui.button(if self.language == Language::Russian { "Удалить модели и память" } else { "Delete models and memory" }).clicked() {
                            self.clear_everything_except_app_settings();
                            self.confirm_clear_all = false;
                            self.show_clear_dialog = false;
                        }
                        if ui.button(if self.language == Language::Russian { "Отмена" } else { "Cancel" }).clicked() {
                            self.confirm_clear_all = false;
                        }
                    });
                });
            if !open { self.confirm_clear_all = false; }
        }

        if self.show_new {
            let mut open = true;
            egui::Window::new(self.tr("new_chat"))
                .open(&mut open)
                .collapsible(false)
                .show(ctx, |ui| {
                    ui.label(self.tr("name"));
                    ui.text_edit_singleline(&mut self.new_title);
                    ui.separator();
                    ui.label(self.tr("installed_models"));

                    let available: Vec<ModelVariant> = self.catalog.iter()
                        .flat_map(|family| family.variants.iter())
                        .filter(|model| crate::models::is_model_file_ready(&self.model_dir.join(&model.filename)))
                        .cloned()
                        .collect();

                    for model in available {
                        if ui.button(format!("{} / {}", model.display_name, model.quantization)).clicked() {
                            self.create_chat(model.id);
                            self.page = Page::Chats;
                            self.show_new = false;
                        }
                    }

                    if ui.button(self.tr("go_catalog")).clicked() {
                        self.page = Page::Catalog;
                        self.show_new = false;
                    }
                });
            if !open {
                self.show_new = false;
            }
        }

        if !self.notice.is_empty() {
            egui::TopBottomPanel::bottom("notice").show(ctx, |ui| {
                ui.label(&self.notice);
            });
        }

        // Wake the UI only while an asynchronous operation is active.
        if self.pending_reply.is_some()
            || self.download_rx.is_some()
            || self.hardware_rx.is_some()
            || self.image_studio.is_busy()
        {
            ctx.request_repaint_after(std::time::Duration::from_millis(
                if self.pending_reply.is_some() { 100 } else { 200 },
            ));
        }
    }
}

impl LocalMindApp {
    fn chat_page(&mut self, ui: &mut egui::Ui) {
        if let Some(id) = self.selected.clone() {
            if let Some(chat) = self.chats.iter().find(|chat| chat.id == id) {
                ui.heading(&chat.title);
                ui.label(format!("{}: {}", self.tr("model_label"), chat.model_id));
                ui.separator();
            }

            // Reserve enough room for the attachment controls, previews, and
            // message editor before laying out the history. Without this cap,
            // a long conversation can push the composer below the window.
            let composer_reserved_height = 28.0
                + 60.0
                + if self.draft_attachments.is_empty() { 0.0 } else { 122.0 }
                + 36.0;
            let history_max_height = (ui.available_height() - composer_reserved_height).max(64.0);

            egui::ScrollArea::vertical()
                .max_height(history_max_height)
                .stick_to_bottom(true)
                .show(ui, |ui| {
                    for message in &self.messages {
                        ui.group(|ui| {
                            ui.strong(if message.role == "user" {
                                self.tr("you")
                            } else {
                                "LocalMind AI"
                            });
                            ui.label(&message.content);
                            for attachment in &message.attachments {
                                let glyph = if attachment.kind == "image" { "🖼" } else if attachment.kind == "spreadsheet" { "📊" } else { "📄" };
                                ui.small(format!("{glyph} {} • {}", attachment.file_name, attachment.mime_type));
                            }
                        });
                    }
                });

            ui.separator();
            ui.horizontal(|ui| {
                let attach_label = if self.language == Language::Russian { "📎 Прикрепить файлы" } else { "📎 Attach files" };
                if ui.button(attach_label).clicked() {
                    let selected = rfd::FileDialog::new()
                        .add_filter("Supported files", &["jpg", "jpeg", "png", "webp", "pdf", "docx", "txt", "xlsx", "csv"])
                        .pick_files();
                    if let Some(paths) = selected {
                        for path in paths {
                            self.add_attachment_path(&path, ui.ctx());
                        }
                    }
                }
                ui.small(if self.language == Language::Russian { "или перетащите файлы сюда" } else { "or drop files here" });
            });

            let mut remove_attachment = None;
            if !self.draft_attachments.is_empty() {
                egui::ScrollArea::horizontal().max_height(122.0).show(ui, |ui| {
                    ui.horizontal(|ui| {
                        for (index, item) in self.draft_attachments.iter().enumerate() {
                            ui.group(|ui| {
                                ui.set_min_width(150.0);
                                if let Some(preview) = &item.preview {
                                    ui.add(egui::Image::new((preview.id(), egui::vec2(96.0, 64.0))));
                                }
                                ui.label(egui::RichText::new(&item.metadata.file_name).strong());
                                let bytes = std::fs::metadata(&item.metadata.path)
                                    .map(|meta| meta.len()).unwrap_or(0);
                                ui.small(format!("{} • {:.0} KB", item.metadata.kind, bytes as f64 / 1024.0));
                                if ui.small_button(if self.language == Language::Russian { "Убрать" } else { "Remove" }).clicked() {
                                    remove_attachment = Some(index);
                                }
                            });
                        }
                    });
                });
            }
            if let Some(index) = remove_attachment {
                let item = self.draft_attachments.remove(index);
                let _ = std::fs::remove_file(item.metadata.path);
            }

            if self.image_studio.is_generating {
                ui.small(if self.language == Language::Russian {
                    "Image Studio сейчас использует видеокарту. Отправка запроса в чат станет доступна после завершения генерации."
                } else {
                    "Image Studio is using the GPU. Chat requests will be available when image generation finishes."
                });
            }
            ui.horizontal(|ui| {
                let input_hint = self.tr("input_hint");
                ui.add_sized(
                    [ui.available_width() - 90.0, 60.0],
                    egui::TextEdit::multiline(&mut self.input).hint_text(input_hint),
                );
                if ui.add_enabled(
                    self.pending_reply.is_none() && !self.image_studio.is_generating,
                    egui::Button::new(self.tr("send")),
                ).clicked() {
                    self.send();
                }
            });
        } else {
            ui.vertical_centered(|ui| {
                ui.add_space(130.0);
                ui.heading(self.tr("welcome"));
                ui.label(self.tr("create_chat_hint"));
                if ui.button(format!("＋ {}", self.tr("new_chat"))).clicked() {
                    self.show_new = true;
                }
                if ui.button(self.tr("nav_catalog")).clicked() {
                    self.page = Page::Catalog;
                }
            });
        }
    }

    fn catalog_page(&mut self, ui: &mut egui::Ui, ctx: &egui::Context) {
        egui::ScrollArea::vertical()
            .auto_shrink([false, false])
            .show(ui, |ui| {
                if let Some(brand) = self.selected_model_brand {
                    self.model_brand_page(ui, brand);
                    return;
                }

                // The panel preview is a layout reference only. The actual
                // interface is made from the five individual card sprites.
                ui.heading(if self.language == Language::Russian {
                    "То, чем пользуемся мы:"
                } else {
                    "Model families"
                });
                ui.label(if self.language == Language::Russian {
                    "Выберите карточку, чтобы посмотреть доступные версии для скачивания."
                } else {
                    "Choose a card to view the available versions for download."
                });
                ui.add_space(10.0);
                self.render_model_brand_cards(ui, ctx);

                ui.add_space(12.0);
                ui.heading(if self.language == Language::Russian {
                    "Остальные модели"
                } else {
                    "Other models"
                });
                ui.label(self.tr("catalog_description"));
                ui.separator();

                // These six model families are now shown in the illustrated
                // selector above. Everything else stays in the original list.
                for family in self.catalog.clone().into_iter()
                    .filter(|family| !Self::is_featured_model_family(&family.id))
                {
            let description = if self.language == Language::Russian {
                family.description.clone()
            } else {
                family.description_en.clone()
            };

            ui.collapsing(
                format!("{} — {}", family.publisher, family.family),
                |ui| {
                    ui.label(description);

                    for model in family.variants {
                        let path = self.model_dir.join(&model.filename);
                        let installed = crate::models::is_model_file_ready(&path);
                        let can_download = self.download_rx.is_none();
                        let notes = if self.language == Language::Russian {
                            model.notes.clone()
                        } else {
                            model.notes_en.clone()
                        };

                        ui.group(|ui| {
                            ui.strong(&model.display_name);
                            ui.label(format!(
                                "{} • {:.2} GB • {} ≥ {:.0} GB • {} {:.1} GB",
                                model.quantization,
                                model.size_gb,
                                self.tr("ram_min"),
                                model.min_ram_gb,
                                self.tr("vram_guide"),
                                model.min_vram_gb
                            ));
                            ui.label(format!("{}: {}", self.tr("license"), model.license));
                            ui.label(notes);
                            ui.small(self.tr("sha_verified"));

                            if installed {
                                ui.colored_label(egui::Color32::LIGHT_GREEN, self.tr("installed"));
                                if ui.button(self.tr("delete_model")).clicked() {
                                    if let Err(error) = std::fs::remove_file(&path) {
                                        self.notice = format!("{}: {error}", self.tr("download_error"));
                                    }
                                    if let Some(projector) = &model.mmproj {
                                        let _ = std::fs::remove_file(self.model_dir.join(&projector.filename));
                                    }
                                }
                            } else if ui.add_enabled(
                                can_download,
                                egui::Button::new(self.tr("download")),
                            ).clicked() {
                                let (tx, rx) = mpsc::channel();
                                download_model(model.clone(), self.model_dir.clone(), tx);
                                self.download_rx = Some(rx);
                                self.download_status = DownloadStatus::Preparing;
                                self.download_done = 0;
                                self.download_total = None;
                            }

                            if let Some(projector) = &model.mmproj {
                                let projector_path = self.model_dir.join(&projector.filename);
                                if projector_path.is_file() {
                                    ui.colored_label(egui::Color32::LIGHT_GREEN, if self.language == Language::Russian {
                                        "Модуль Vision установлен"
                                    } else { "Image support installed" });
                                } else if installed && ui.add_enabled(
                                    can_download,
                                    egui::Button::new(format!(
                                        "{} ({:.2} GB)",
                                        if self.language == Language::Russian { "Скачать поддержку изображений" } else { "Download image support" },
                                        projector.size_gb
                                    )),
                                ).clicked() {
                                    let mut component = model.clone();
                                    component.filename = projector.filename.clone();
                                    component.url = projector.url.clone();
                                    component.sha256 = projector.sha256.clone();
                                    component.size_gb = projector.size_gb;
                                    let (tx, rx) = mpsc::channel();
                                    download_model(component, self.model_dir.clone(), tx);
                                    self.download_rx = Some(rx);
                                    self.download_status = DownloadStatus::Preparing;
                                    self.download_done = 0;
                                    self.download_total = None;
                                }
                            }

                            ui.hyperlink_to(
                                self.tr("source"),
                                model.official_repository.clone(),
                            );
                        });
                    }
                },
            );
        }

                self.render_download_summary(ui);
            });
    }

    fn is_featured_model_family(family_id: &str) -> bool {
        ModelBrand::ALL.iter().any(|brand| brand.family_ids().contains(&family_id))
    }

    fn render_model_brand_cards(&mut self, ui: &mut egui::Ui, ctx: &egui::Context) {
        let available_width = ui.available_width().max(520.0);
        let gap = 10.0;
        let card_width = ((available_width - gap * 4.0) / 5.0).min(190.0).max(100.0);
        let total_width = card_width * 5.0 + gap * 4.0;
        let left_offset = ((available_width - total_width) * 0.5).max(0.0);
        let textures = if self.dark {
            &self.model_cards_dark
        } else {
            &self.model_cards_light
        };
        let card_heights: Vec<f32> = textures.iter().map(|texture| {
            texture.as_ref().map(|texture| {
                let size = texture.size_vec2();
                card_width * size.y / size.x.max(1.0)
            }).unwrap_or(card_width)
        }).collect();
        let row_height = card_heights.iter().copied().fold(0.0_f32, f32::max);

        // Every original PNG is a separate button, displayed at its native aspect ratio.
        let (row_rect, _) = ui.allocate_exact_size(
            egui::vec2(available_width, row_height + 18.0),
            egui::Sense::hover(),
        );
        let base_rects: Vec<egui::Rect> = (0..5)
            .map(|index| {
                let x = row_rect.min.x + left_offset + index as f32 * (card_width + gap);
                egui::Rect::from_min_size(
                    egui::pos2(x, row_rect.min.y + 8.0),
                    egui::vec2(card_width, card_heights[index]),
                )
            })
            .collect();

        // Use the unshifted hit areas to keep hover stable while the cards
        // animate away from the pointer.
        let pointer = ctx.input(|input| input.pointer.hover_pos());
        let hovered_index = pointer.and_then(|position| {
            base_rects.iter().position(|rect| rect.contains(position))
        });


        for (index, brand) in ModelBrand::ALL.iter().copied().enumerate() {
            let Some(texture) = textures[index].as_ref() else {
                continue;
            };

            let card_id = ui.make_persistent_id(("model-brand-card", index));
            let target_shift = match hovered_index {
                Some(hovered) if index < hovered => -4.0,
                Some(hovered) if index > hovered => 4.0,
                _ => 0.0,
            };
            let horizontal_shift =
                ctx.animate_value_with_time(card_id.with("shift"), target_shift, 0.18);
            let lift = ctx.animate_value_with_time(
                card_id.with("lift"),
                if hovered_index == Some(index) { 6.0 } else { 0.0 },
                0.18,
            );
            let rect = base_rects[index].translate(egui::vec2(horizontal_shift, -lift));

            // The PNG itself is the entire clickable button: no separate
            // painter image and no invisible click target laid over it.
            let response = ui.put(
                rect,
                egui::ImageButton::new((texture.id(), rect.size()))
                    .frame(false)
                    .tint(egui::Color32::WHITE),
            );
            if response.clicked() {
                self.selected_model_brand = Some(brand);
            }
        }

        ui.add_space(6.0);
    }

    fn model_brand_page(&mut self, ui: &mut egui::Ui, brand: ModelBrand) {
        if ui.button(if self.language == Language::Russian {
            "←  Назад"
        } else {
            "←  Back"
        }).clicked() {
            self.selected_model_brand = None;
            return;
        }

        ui.add_space(8.0);
        ui.horizontal(|ui| {
            let card = if self.dark {
                self.model_cards_dark[brand.index()].as_ref()
            } else {
                self.model_cards_light[brand.index()].as_ref()
            };
            if let Some(card) = card {
                let size = card.size_vec2();
                let display = egui::vec2(68.0, 68.0 * size.y / size.x.max(1.0));
                ui.image((card.id(), display));
            }
            ui.vertical(|ui| {
                ui.heading(brand.title());
                ui.label(if self.language == Language::Russian {
                    "Доступные версии для локального скачивания"
                } else {
                    "Available versions for local download"
                });
            });
        });
        ui.separator();

        let families: Vec<ModelFamily> = self.catalog.iter()
            .filter(|family| brand.family_ids().contains(&family.id.as_str()))
            .cloned()
            .collect();

        if families.is_empty() {
            ui.group(|ui| {
                ui.strong(if self.language == Language::Russian {
                    "Пока нет доступных версий для скачивания"
                } else {
                    "No downloadable versions are available yet"
                });
                ui.label(if self.language == Language::Russian {
                    "В текущем каталоге LocalMind для этой категории пока нет локальных моделей."
                } else {
                    "The current LocalMind catalogue does not contain local models in this category yet."
                });
            });
        } else {
            for family in families {
                ui.add_space(6.0);
                ui.heading(&family.family);
                ui.label(if self.language == Language::Russian {
                    family.description.as_str()
                } else {
                    family.description_en.as_str()
                });
                for model in family.variants {
                    self.render_featured_model_variant(ui, model);
                }
            }
        }

        self.render_download_summary(ui);
    }

    fn render_featured_model_variant(&mut self, ui: &mut egui::Ui, model: ModelVariant) {
        let path = self.model_dir.join(&model.filename);
        let installed = crate::models::is_model_file_ready(&path);
        let can_download = self.download_rx.is_none();
        let notes = if self.language == Language::Russian {
            model.notes.clone()
        } else {
            model.notes_en.clone()
        };

        ui.group(|ui| {
            ui.strong(&model.display_name);
            ui.label(format!(
                "{} • {:.2} GB • {} ≥ {:.0} GB • {} {:.1} GB",
                model.quantization,
                model.size_gb,
                self.tr("ram_min"),
                model.min_ram_gb,
                self.tr("vram_guide"),
                model.min_vram_gb
            ));
            ui.label(format!("{}: {}", self.tr("license"), model.license));
            ui.label(notes);
            ui.small(self.tr("sha_verified"));

            if installed {
                ui.colored_label(egui::Color32::LIGHT_GREEN, self.tr("installed"));
                if ui.button(self.tr("delete_model")).clicked() {
                    if let Err(error) = std::fs::remove_file(&path) {
                        self.notice = format!("{}: {error}", self.tr("download_error"));
                    }
                    if let Some(projector) = &model.mmproj {
                        let _ = std::fs::remove_file(self.model_dir.join(&projector.filename));
                    }
                }
            } else if ui.add_enabled(
                can_download,
                egui::Button::new(self.tr("download")),
            ).clicked() {
                let (tx, rx) = mpsc::channel();
                download_model(model.clone(), self.model_dir.clone(), tx);
                self.download_rx = Some(rx);
                self.download_status = DownloadStatus::Preparing;
                self.download_done = 0;
                self.download_total = None;
            }

            if let Some(projector) = &model.mmproj {
                let projector_path = self.model_dir.join(&projector.filename);
                if projector_path.is_file() {
                    ui.colored_label(egui::Color32::LIGHT_GREEN, if self.language == Language::Russian {
                        "Модуль Vision установлен"
                    } else {
                        "Image support installed"
                    });
                } else if installed && ui.add_enabled(
                    can_download,
                    egui::Button::new(format!(
                        "{} ({:.2} GB)",
                        if self.language == Language::Russian {
                            "Скачать поддержку изображений"
                        } else {
                            "Download image support"
                        },
                        projector.size_gb
                    )),
                ).clicked() {
                    let mut component = model.clone();
                    component.filename = projector.filename.clone();
                    component.url = projector.url.clone();
                    component.sha256 = projector.sha256.clone();
                    component.size_gb = projector.size_gb;
                    let (tx, rx) = mpsc::channel();
                    download_model(component, self.model_dir.clone(), tx);
                    self.download_rx = Some(rx);
                    self.download_status = DownloadStatus::Preparing;
                    self.download_done = 0;
                    self.download_total = None;
                }
            }

            ui.hyperlink_to(
                self.tr("source"),
                model.official_repository.clone(),
            );
        });
    }

    fn render_download_summary(&self, ui: &mut egui::Ui) {
        ui.separator();
        ui.label(self.download_status_text());
        if let Some(total) = self.download_total {
            if total > 0 {
                ui.add(
                    egui::ProgressBar::new(self.download_done as f32 / total as f32)
                        .show_percentage(),
                );
            }
        }
    }

    fn tester_page(&mut self, ui: &mut egui::Ui) {
        ui.heading(self.tr("nav_tester"));
        ui.label(self.tr("tester_description"));

        if ui.add_enabled(
            self.hardware_rx.is_none(),
            egui::Button::new(self.tr("measure_pc")),
        ).clicked() {
            let (tx, rx) = mpsc::channel();
            std::thread::spawn(move || {
                let _ = tx.send(inspect());
            });
            self.hardware_rx = Some(rx);
        }

        if self.hardware_rx.is_some() {
            ui.label(self.tr("checking_hardware"));
        }

        if let Some(hardware) = self.hardware.clone() {
            ui.group(|ui| {
                let cpu_name = if hardware.cpu_name.is_empty() {
                    self.tr("unknown_cpu")
                } else {
                    hardware.cpu_name.as_str()
                };
                ui.label(format!("{}: {}", self.tr("cpu"), cpu_name));
                ui.label(format!(
                    "{}: {}",
                    self.tr("logical_threads"),
                    hardware.logical_cores
                ));
                ui.label(format!(
                    "{}: {:.1} GB ({} {:.1} GB)",
                    self.tr("ram_total_available"),
                    hardware.total_ram_gb,
                    self.tr("ram_available"),
                    hardware.available_ram_gb
                ));
                ui.label(format!(
                    "{}: {:.1} GB",
                    self.tr("free_disk"),
                    hardware.free_disk_gb
                ));
                ui.label(self.gpu_summary(&hardware));
            });

            ui.separator();
            ui.heading(self.tr("compatibility"));

            for model in self.catalog.iter().flat_map(|family| family.variants.iter()) {
                let ram_ok = hardware.total_ram_gb >= model.min_ram_gb;
                let disk_ok = hardware.free_disk_gb >= model.size_gb * 1.1;
                let available_vram = hardware.free_vram_gb.or(hardware.total_vram_gb);
                let vram_low = available_vram
                    .map(|vram| vram < model.min_vram_gb)
                    .unwrap_or(false);

                let status = if !ram_ok || !disk_ok {
                    self.tr("compat_insufficient")
                } else if !hardware.nvidia_smi_available || hardware.total_vram_gb.is_none() {
                    self.tr("compat_cpu_mode")
                } else if vram_low {
                    self.tr("compat_partial_cpu")
                } else {
                    self.tr("compat_ok")
                };

                ui.label(format!("{} — {}", model.display_name, status));
            }
        }
    }


    fn clear_local_memory(&mut self) -> bool {
        if let Some(database) = &self.db {
            if let Err(error) = database.clear_memory() {
                self.notice = format!("Не удалось очистить историю: {error}");
                return false;
            }
        }
        if self.attachment_dir.exists() {
            if let Err(error) = std::fs::remove_dir_all(&self.attachment_dir) {
                self.notice = format!("Не удалось очистить папку вложений: {error}");
                return false;
            }
        }
        if let Err(error) = std::fs::create_dir_all(&self.attachment_dir) {
            self.notice = format!("Не удалось восстановить папку вложений: {error}");
            return false;
        }
        self.draft_attachments.clear();
        self.chats.clear();
        self.messages.clear();
        self.selected = None;
        self.notice = if self.language == Language::Russian {
            "Память чатов очищена. Модели и настройки сохранены.".into()
        } else { "Chat memory cleared. Models and settings were preserved.".into() };
        true
    }

    fn clear_everything_except_app_settings(&mut self) {
        // Do not remove image assets while an image operation is still active.
        if self.image_studio.is_busy() {
            self.notice = "Сначала дождитесь завершения или отмените загрузку/генерацию изображений.".into();
            return;
        }
        // Never delete model files if the chat database could not be cleared.
        if !self.clear_local_memory() {
            return;
        }
        if let Err(error) = self.image_studio.clear_models() {
            self.notice = format!("Не удалось очистить модели изображений: {error}");
            return;
        }
        match std::fs::remove_dir_all(&self.model_dir) {
            Ok(()) => {
                if let Err(error) = std::fs::create_dir_all(&self.model_dir) {
                    self.notice = format!("Could not recreate model folder: {error}");
                    return;
                }
                self.notice = if self.language == Language::Russian {
                    "Модели и память удалены. Настройки LocalMind сохранены.".into()
                } else { "Models and memory deleted. LocalMind settings were preserved.".into() };
            }
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => {
                let _ = std::fs::create_dir_all(&self.model_dir);
                self.notice = if self.language == Language::Russian {
                    "Модели и память очищены. Настройки LocalMind сохранены.".into()
                } else { "Models and memory cleared. LocalMind settings were preserved.".into() };
            }
            Err(error) => self.notice = format!("Could not remove models: {error}"),
        }
    }

    fn image_studio_page(&mut self, ui: &mut egui::Ui, _ctx: &egui::Context) {
        let russian = self.language == Language::Russian;
        egui::ScrollArea::vertical()
            .auto_shrink([false, false])
            .show(ui, |ui| {
                ui.heading("Image Studio");
                ui.label(if russian {
                    "Создавайте изображения локально. Результаты не отправляются в облако и не попадают в галерею."
                } else {
                    "Generate images locally. Results are not sent to the cloud or collected in a gallery."
                });
                ui.add_space(12.0);

                ui.group(|ui| {
                    ui.horizontal(|ui| {
                        ui.vertical(|ui| {
                            ui.strong("Stable Diffusion XL Base 1.0");
                            ui.label(if russian {
                                "Базовая модель • около 6,94 ГБ • лицензия OpenRAIL++"
                            } else {
                                "Base image model • about 6.94 GB • OpenRAIL++ license"
                            });
                            ui.hyperlink_to(
                                if russian { "Страница модели и лицензия" } else { "Model card and license" },
                                "https://huggingface.co/stabilityai/stable-diffusion-xl-base-1.0",
                            );
                        });
                        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                            if self.image_studio.model_installed() {
                                ui.colored_label(egui::Color32::LIGHT_GREEN, if russian { "Установлена" } else { "Installed" });
                            } else {
                                ui.label(if russian { "Не установлена" } else { "Not installed" });
                            }
                        });
                    });

                    match self.image_studio.download_status.clone() {
                        ImageDownloadStatus::Downloading { done, total } => {
                            let fraction = total
                                .map(|total| (done as f32 / total.max(1) as f32).clamp(0.0, 1.0))
                                .unwrap_or(0.0);
                            ui.add(egui::ProgressBar::new(fraction).show_percentage());
                            let downloaded = done as f64 / 1_000_000_000.0;
                            let total_gb = total.map(|value| value as f64 / 1_000_000_000.0);
                            ui.label(match total_gb {
                                Some(total) => format!("{downloaded:.2} / {total:.2} GB"),
                                None => format!("{downloaded:.2} GB"),
                            });
                            if ui.button(if russian { "Отменить загрузку" } else { "Cancel download" }).clicked() {
                                self.image_studio.cancel_download();
                            }
                        }
                        ImageDownloadStatus::Verifying => {
                            ui.spinner();
                            ui.label(if russian { "Проверка SHA-256 модели…" } else { "Verifying model SHA-256…" });
                        }
                        ImageDownloadStatus::Failed(error) => {
                            ui.colored_label(egui::Color32::LIGHT_RED, format!("{}: {error}", if russian { "Ошибка загрузки" } else { "Download error" }));
                        }
                        ImageDownloadStatus::Canceled => {
                            ui.label(if russian {
                                "Загрузка отменена. Уже скачанное сохранено — можно продолжить позже."
                            } else {
                                "Download canceled. Downloaded data is kept so you can resume later."
                            });
                        }
                        ImageDownloadStatus::Ready | ImageDownloadStatus::Idle => {}
                    }

                    if !self.image_studio.model_installed() && !self.image_studio.is_busy() {
                        if ui.button(if russian { "Скачать модель (6,94 ГБ)" } else { "Download model (6.94 GB)" }).clicked() {
                            self.image_studio.start_model_download();
                        }
                    }
                });

                ui.add_space(12.0);
                ui.label(egui::RichText::new(if russian { "Что нарисовать?" } else { "What should be generated?" }).strong());
                ui.add(
                    egui::TextEdit::multiline(&mut self.image_studio.prompt)
                        .desired_rows(5)
                        .desired_width(f32::INFINITY)
                        .hint_text(if russian {
                            "Например: старинный замок на скале, туман, рассвет, кинематографическое освещение…"
                        } else {
                            "Example: an ancient castle on a cliff, fog, sunrise, cinematic lighting…"
                        }),
                );

                ui.collapsing(if russian { "Дополнительные параметры" } else { "Advanced settings" }, |ui| {
                    ui.label(if russian { "Негативный промпт" } else { "Negative prompt" });
                    ui.add(
                        egui::TextEdit::multiline(&mut self.image_studio.negative_prompt)
                            .desired_rows(2)
                            .desired_width(f32::INFINITY),
                    );

                    ui.horizontal(|ui| {
                        ui.label(if russian { "Ширина" } else { "Width" });
                        egui::ComboBox::from_id_salt("image-width")
                            .selected_text(format!("{} px", self.image_studio.width))
                            .show_ui(ui, |ui| {
                                ui.selectable_value(&mut self.image_studio.width, 768, "768 px");
                                ui.selectable_value(&mut self.image_studio.width, 1024, "1024 px");
                            });
                        ui.label(if russian { "Высота" } else { "Height" });
                        egui::ComboBox::from_id_salt("image-height")
                            .selected_text(format!("{} px", self.image_studio.height))
                            .show_ui(ui, |ui| {
                                ui.selectable_value(&mut self.image_studio.height, 768, "768 px");
                                ui.selectable_value(&mut self.image_studio.height, 1024, "1024 px");
                            });
                    });

                    ui.add(egui::Slider::new(&mut self.image_studio.steps, 10..=60)
                        .text(if russian { "Шаги" } else { "Steps" }));
                    ui.add(egui::Slider::new(&mut self.image_studio.cfg_scale, 1.0..=12.0)
                        .text("CFG scale"));

                    ui.horizontal(|ui| {
                        ui.checkbox(&mut self.image_studio.random_seed, if russian { "Случайный seed" } else { "Random seed" });
                        if !self.image_studio.random_seed {
                            ui.add(egui::DragValue::new(&mut self.image_studio.seed).range(0..=2_147_483_647));
                        }
                    });
                    ui.horizontal(|ui| {
                        ui.radio_value(&mut self.image_studio.use_cpu_backend, false, "GPU (Vulkan)");
                        ui.radio_value(&mut self.image_studio.use_cpu_backend, true, "CPU");
                    });
                    if self.image_studio.use_cpu_backend {
                        ui.small(if russian {
                            "CPU-режим работает заметно медленнее GPU."
                        } else {
                            "CPU mode is considerably slower than GPU."
                        });
                    }
                });

                let backend = if self.image_studio.use_cpu_backend { "cpu" } else { "vulkan" };
                let cli_path = app_root().join("runtime").join("image").join(backend).join("sd-cli.exe");
                let engine_ready = cli_path.is_file();
                if !engine_ready {
                    ui.colored_label(egui::Color32::LIGHT_RED, if russian {
                        "Не найден движок генерации. Проверьте комплект LocalMind."
                    } else {
                        "Image generation engine is missing. Check the LocalMind package."
                    });
                }

                ui.add_space(8.0);
                if self.image_studio.is_generating {
                    ui.horizontal(|ui| {
                        ui.spinner();
                        ui.label(if russian { "Создаём изображение…" } else { "Generating image…" });
                        if ui.button(if russian { "Отменить" } else { "Cancel" }).clicked() {
                            self.image_studio.cancel_generation();
                        }
                    });
                } else {
                    let can_generate = self.image_studio.model_installed()
                        && engine_ready
                        && self.pending_reply.is_none()
                        && !self.image_studio.prompt.trim().is_empty()
                        && !self.image_studio.is_busy();
                    if ui.add_enabled(
                        can_generate,
                        egui::Button::new(if russian { "✦  Сгенерировать" } else { "✦  Generate image" })
                            .min_size(egui::vec2(210.0, 42.0)),
                    ).clicked() {
                        let _ = self.engine_tx.send(EngineCommand::Unload);
                        if let Err(error) = self.image_studio.start_generation(cli_path) {
                            self.image_studio.last_error = Some(format!("{error:#}"));
                        }
                    }
                }

                if !self.image_studio.generation_message.is_empty() {
                    ui.label(&self.image_studio.generation_message);
                }
                if let Some(error) = &self.image_studio.last_error {
                    ui.colored_label(egui::Color32::LIGHT_RED, error);
                }

                let preview = self.image_studio.preview.clone();
                if let Some(texture) = preview {
                    ui.add_space(12.0);
                    ui.separator();
                    ui.heading(if russian { "Результат" } else { "Result" });
                    let source_size = texture.size_vec2();
                    let scale = (640.0 / source_size.x)
                        .min(560.0 / source_size.y)
                        .min(1.0);
                    ui.vertical_centered(|ui| {
                        ui.add(egui::Image::new((texture.id(), source_size * scale)));
                    });
                    ui.horizontal(|ui| {
                        if ui.button(if russian { "Сохранить…" } else { "Save as…" }).clicked() {
                            if let Err(error) = self.image_studio.save_result() {
                                self.image_studio.last_error = Some(format!("{error:#}"));
                            }
                        }
                        if self.image_studio.saved_path.is_some()
                            && ui.button(if russian { "Показать файл" } else { "Show file" }).clicked()
                        {
                            self.image_studio.open_saved_location();
                        }
                    });
                    if let Some(path) = &self.image_studio.saved_path {
                        ui.small(if russian {
                            format!("Сохранено: {}", path.display())
                        } else {
                            format!("Saved: {}", path.display())
                        });
                    } else {
                        ui.small(if russian {
                            "Результат временный. Нажмите «Сохранить…», чтобы оставить его на компьютере."
                        } else {
                            "The result is temporary. Use Save as… to keep a copy on your computer."
                        });
                    }
                }
            });
    }

    fn settings_page(&mut self, ui: &mut egui::Ui, ctx: &egui::Context) {
        ui.heading(self.tr("settings_title"));

        let old_dark = self.dark;
        let old_language = self.language;
        let dark_label = self.tr("dark_theme");
        ui.checkbox(&mut self.dark, dark_label);

        if old_dark != self.dark {
            self.apply_theme(ctx);
        }

        let language_label = self.tr("language");
        ui.horizontal(|ui| {
            ui.label(language_label);
            egui::ComboBox::from_id_salt("language")
                .selected_text(self.language.label())
                .show_ui(ui, |ui| {
                    for language in Language::ALL {
                        ui.selectable_value(
                            &mut self.language,
                            language,
                            language.label(),
                        );
                    }
                });
        });

        if old_language != self.language {
            if self.new_title == old_language.text("new_chat") {
                self.new_title = self.tr("new_chat").to_owned();
            }
        }

        if old_dark != self.dark || old_language != self.language {
            self.persist_settings();
        }

        ui.separator();
        ui.label(format!(
            "{}: {}",
            self.tr("models_folder"),
            self.model_dir.display()
        ));
        ui.label(self.tr("history_location"));

        ui.separator();
        ui.add_space(12.0);
        ui.vertical_centered(|ui| {
            let logo = if self.dark {
                self.logo_dark.as_ref()
            } else {
                self.logo_light.as_ref()
            };

            if let Some(texture) = logo {
                ui.add(egui::Image::new((
                    texture.id(),
                    egui::vec2(128.0, 128.0),
                )));
            }

            ui.add_space(4.0);
            ui.label(egui::RichText::new(self.tr("team_signature")).strong());
            ui.small(self.tr("team_subtitle"));
        });
        ui.add_space(10.0);
        ui.separator();
        ui.add_space(8.0);
        ui.vertical_centered(|ui| {
            let label = if self.language == Language::Russian { "Очистить" } else { "Clear" };
            if ui.add_sized([180.0, 38.0], egui::Button::new(
                egui::RichText::new(label).color(egui::Color32::WHITE)
            ).fill(egui::Color32::from_rgb(180, 35, 35))).clicked() {
                self.show_clear_dialog = true;
            }
        });
    }
}


#[cfg(test)]
mod tests {
    #[test]
    fn supplied_model_cards_are_valid_transparent_pngs() {
        let cards: [&[u8]; 10] = [
            include_bytes!("../../uploads/Model/DeepSeek_w.png"),
            include_bytes!("../../uploads/Model/DeepSeek_B.png"),
            include_bytes!("../../uploads/Model/GPT_W.png"),
            include_bytes!("../../uploads/Model/GPT_B.png"),
            include_bytes!("../../uploads/Model/QWEN_W.png"),
            include_bytes!("../../uploads/Model/Qwen_B.png"),
            include_bytes!("../../uploads/Model/Gemma_W.png"),
            include_bytes!("../../uploads/Model/Gemma_B.png"),
            include_bytes!("../../uploads/Model/Liama_W.png"),
            include_bytes!("../../uploads/Model/Liama_B.png"),
        ];

        for bytes in cards {
            let image = image::load_from_memory(bytes)
                .expect("supplied model card should be a valid PNG")
                .into_rgba8();
            assert!(image.width() > 0 && image.height() > 0);
            assert!(image.pixels().any(|pixel| pixel[3] == 0),
                "supplied model card should preserve its transparent background");
        }
    }

    #[test]
    fn embedded_team_logos_are_valid_png_images() {
        let light = image::load_from_memory(include_bytes!("../assets/k-and-m-light.png"))
            .expect("light-theme K and M logo should be a valid image");
        let dark = image::load_from_memory(include_bytes!("../assets/k-and-m-dark.png"))
            .expect("dark-theme K and M logo should be a valid image");

        assert_eq!((light.width(), light.height()), (256, 256));
        assert_eq!((dark.width(), dark.height()), (256, 256));
    }
}
