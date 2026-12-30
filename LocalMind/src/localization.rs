use serde::{Deserialize, Serialize};
use std::{fs, io, path::Path};

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Language {
    Russian,
    English,
}

impl Default for Language {
    fn default() -> Self {
        Self::Russian
    }
}

impl Language {
    pub fn label(self) -> &'static str {
        match self {
            Self::Russian => "Русский",
            Self::English => "English",
        }
    }

    pub fn text(self, key: &str) -> &'static str {
        match (self, key) {
            (Self::Russian, "nav_chats") => "Чаты",
            (Self::English, "nav_chats") => "Chats",
            (Self::Russian, "nav_tester") => "Тестер ПК",
            (Self::English, "nav_tester") => "PC tester",
            (Self::Russian, "nav_catalog") => "Каталог моделей",
            (Self::English, "nav_catalog") => "Model catalogue",
            (Self::Russian, "nav_settings") => "Настройки",
            (Self::English, "nav_settings") => "Settings",
            (Self::Russian, "history") => "История чатов",
            (Self::English, "history") => "Chat history",
            (Self::Russian, "offline_local") => "Локальная работа • без облака",
            (Self::English, "offline_local") => "Local inference • no cloud",
            (Self::Russian, "new_chat") => "Новый чат",
            (Self::English, "new_chat") => "New chat",
            (Self::Russian, "name") => "Название",
            (Self::English, "name") => "Name",
            (Self::Russian, "installed_models") => "Установленные модели:",
            (Self::English, "installed_models") => "Installed models:",
            (Self::Russian, "go_catalog") => "Перейти в каталог моделей",
            (Self::English, "go_catalog") => "Open model catalogue",
            (Self::Russian, "send") => "Отправить",
            (Self::English, "send") => "Send",
            (Self::Russian, "input_hint") => "Введите сообщение…",
            (Self::English, "input_hint") => "Type a message…",
            (Self::Russian, "attachments_soon") => "Поддержка вложений будет добавлена отдельным этапом.",
            (Self::English, "attachments_soon") => "File attachments are planned for a later update.",
            (Self::Russian, "welcome") => "Добро пожаловать в LocalMind",
            (Self::English, "welcome") => "Welcome to LocalMind",
            (Self::Russian, "create_chat_hint") => "Создайте чат и выберите установленную модель.",
            (Self::English, "create_chat_hint") => "Create a chat and choose an installed model.",
            (Self::Russian, "model_label") => "Модель",
            (Self::English, "model_label") => "Model",
            (Self::Russian, "you") => "Вы",
            (Self::English, "you") => "You",
            (Self::Russian, "catalog_description") => "Выберите модель. Перед загрузкой LocalMind проверит SHA-256 файла.",
            (Self::English, "catalog_description") => "Choose a model. LocalMind verifies the file's SHA-256 checksum after download.",
            (Self::Russian, "ram_min") => "ОЗУ от",
            (Self::English, "ram_min") => "RAM from",
            (Self::Russian, "vram_guide") => "Ориентир VRAM",
            (Self::English, "vram_guide") => "VRAM guideline",
            (Self::Russian, "license") => "Лицензия",
            (Self::English, "license") => "License",
            (Self::Russian, "sha_verified") => "SHA-256 проверяется после загрузки",
            (Self::English, "sha_verified") => "SHA-256 is checked after download",
            (Self::Russian, "installed") => "Установлена",
            (Self::English, "installed") => "Installed",
            (Self::Russian, "delete_model") => "Удалить модель",
            (Self::English, "delete_model") => "Delete model",
            (Self::Russian, "download") => "Скачать",
            (Self::English, "download") => "Download",
            (Self::Russian, "source") => "Источник",
            (Self::English, "source") => "Source",
            (Self::Russian, "download_idle") => "Нет активных загрузок",
            (Self::English, "download_idle") => "No active downloads",
            (Self::Russian, "download_preparing") => "Подготовка загрузки…",
            (Self::English, "download_preparing") => "Preparing download…",
            (Self::Russian, "download_progress") => "Загрузка…",
            (Self::English, "download_progress") => "Downloading…",
            (Self::Russian, "download_verifying") => "Проверка целостности файла…",
            (Self::English, "download_verifying") => "Verifying file integrity…",
            (Self::Russian, "download_finished") => "Загрузка завершена",
            (Self::English, "download_finished") => "Download complete",
            (Self::Russian, "download_error") => "Ошибка загрузки",
            (Self::English, "download_error") => "Download error",
            (Self::Russian, "download_interrupted") => "Загрузка прервана.",
            (Self::English, "download_interrupted") => "Download interrupted.",
            (Self::Russian, "tester_description") => "Характеристики компьютера и предварительная совместимость с моделями.",
            (Self::English, "tester_description") => "Computer specifications and estimated model compatibility.",
            (Self::Russian, "measure_pc") => "Проверить ПК",
            (Self::English, "measure_pc") => "Check PC",
            (Self::Russian, "checking_hardware") => "Проверка оборудования…",
            (Self::English, "checking_hardware") => "Checking hardware…",
            (Self::Russian, "cpu") => "Процессор",
            (Self::English, "cpu") => "CPU",
            (Self::Russian, "logical_threads") => "Логических потоков",
            (Self::English, "logical_threads") => "Logical threads",
            (Self::Russian, "ram_total_available") => "ОЗУ: всего",
            (Self::English, "ram_total_available") => "RAM: total",
            (Self::Russian, "ram_available") => "доступно",
            (Self::English, "ram_available") => "available",
            (Self::Russian, "free_disk") => "Свободно на дисках",
            (Self::English, "free_disk") => "Free disk space",
            (Self::Russian, "compatibility") => "Предварительная совместимость",
            (Self::English, "compatibility") => "Estimated compatibility",
            (Self::Russian, "compat_insufficient") => "Не хватает ОЗУ или свободного места",
            (Self::English, "compat_insufficient") => "Not enough RAM or free disk space",
            (Self::Russian, "compat_cpu_mode") => "Показатели GPU недоступны; возможен CPU-режим",
            (Self::English, "compat_cpu_mode") => "GPU metrics unavailable; CPU mode may be used",
            (Self::Russian, "compat_partial_cpu") => "Часть слоёв может перейти на CPU; будет медленнее",
            (Self::English, "compat_partial_cpu") => "Some layers may run on the CPU; this will be slower",
            (Self::Russian, "compat_ok") => "Подходит по базовым требованиям",
            (Self::English, "compat_ok") => "Meets the basic requirements",
            (Self::Russian, "unknown_cpu") => "Процессор не определён",
            (Self::English, "unknown_cpu") => "CPU not detected",
            (Self::Russian, "gpu_unavailable") => "Данные NVIDIA GPU недоступны через nvidia-smi",
            (Self::English, "gpu_unavailable") => "NVIDIA GPU data unavailable through nvidia-smi",
            (Self::Russian, "vram_total") => "VRAM всего",
            (Self::English, "vram_total") => "Total VRAM",
            (Self::Russian, "vram_free") => "свободно",
            (Self::English, "vram_free") => "free",
            (Self::Russian, "vram_free_unknown") => "свободная память неизвестна",
            (Self::English, "vram_free_unknown") => "free memory unavailable",
            (Self::Russian, "settings_title") => "Настройки",
            (Self::English, "settings_title") => "Settings",
            (Self::Russian, "dark_theme") => "Тёмная тема",
            (Self::English, "dark_theme") => "Dark theme",
            (Self::Russian, "language") => "Язык",
            (Self::English, "language") => "Language",
            (Self::Russian, "models_folder") => "Папка моделей",
            (Self::English, "models_folder") => "Models folder",
            (Self::Russian, "history_location") => "История чатов хранится в локальной папке приложения.",
            (Self::English, "history_location") => "Chat history is stored in the application's local data folder.",
            (Self::Russian, "settings_save_error") => "Не удалось сохранить настройки",
            (Self::English, "settings_save_error") => "Could not save settings",
            (Self::Russian, "model_start_error") => "Ошибка запуска модели",
            (Self::English, "model_start_error") => "Model startup failed",
            (Self::Russian, "model_generation_error") => "Ошибка генерации",
            (Self::English, "model_generation_error") => "Generation failed",
            (Self::Russian, "model_missing") => "Модель отсутствует в каталоге.",
            (Self::English, "model_missing") => "This model is no longer in the catalogue.",
            (Self::Russian, "download_model_first") => "Сначала скачайте модель.",
            (Self::English, "download_model_first") => "Download the model first.",
            (Self::Russian, "engine_closed") => "Фоновый движок завершился. Перезапустите LocalMind.",
            (Self::English, "engine_closed") => "The background engine stopped. Restart LocalMind.",
            (Self::Russian, "request_sent") => "Запрос отправлен локальной модели…",
            (Self::English, "request_sent") => "Request sent to the local model…",
            (Self::Russian, "engine_no_answer") => "Локальный движок завершился без ответа.",
            (Self::English, "engine_no_answer") => "The local engine stopped without returning a response.",
            (Self::Russian, "hardware_check_failed") => "Не удалось проверить оборудование.",
            (Self::English, "hardware_check_failed") => "Hardware inspection failed.",
            (Self::Russian, _) => "Перевод не найден",
            (Self::English, _) => "Missing translation",
        }
    }
}

#[derive(Clone, Copy, Debug, Serialize, Deserialize)]
pub struct AppSettings {
    #[serde(default)]
    pub language: Language,
    #[serde(default = "default_dark")]
    pub dark: bool,
}

fn default_dark() -> bool {
    true
}

impl Default for AppSettings {
    fn default() -> Self {
        Self {
            language: Language::Russian,
            dark: true,
        }
    }
}

impl AppSettings {
    pub fn load(path: &Path) -> Self {
        fs::read(path)
            .ok()
            .and_then(|bytes| serde_json::from_slice(&bytes).ok())
            .unwrap_or_default()
    }

    pub fn save(&self, path: &Path) -> io::Result<()> {
        if let Some(parent) = path.parent() {
            fs::create_dir_all(parent)?;
        }
        let bytes = serde_json::to_vec_pretty(self)
            .map_err(|error| io::Error::new(io::ErrorKind::InvalidData, error))?;
        let mut file = fs::File::create(path)?;
        use std::io::Write;
        file.write_all(&bytes)?;
        file.sync_all()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn settings_round_trip_preserves_language_and_theme() {
        let path = std::env::temp_dir().join(format!(
            "localmind-settings-test-{}.json",
            std::process::id()
        ));
        let expected = AppSettings {
            language: Language::English,
            dark: false,
        };

        expected.save(&path).expect("settings should save");
        let actual = AppSettings::load(&path);

        assert_eq!(actual.language, expected.language);
        assert_eq!(actual.dark, expected.dark);
        let _ = fs::remove_file(path);
    }

    #[test]
    fn russian_and_english_have_distinct_ui_labels() {
        assert_ne!(
            Language::Russian.text("nav_catalog"),
            Language::English.text("nav_catalog")
        );
        assert_ne!(
            Language::Russian.text("compat_partial_cpu"),
            Language::English.text("compat_partial_cpu")
        );
    }
}
