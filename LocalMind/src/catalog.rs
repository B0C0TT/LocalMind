use serde::{Deserialize, Serialize};
use std::{fs, path::Path};

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct ModelVariant {
    pub id: String,
    pub display_name: String,
    pub filename: String,
    pub url: String,
    pub format: String,
    pub quantization: String,
    pub size_gb: f32,
    pub min_ram_gb: f32,
    pub min_vram_gb: f32,
    pub context: u32,
    pub license: String,
    pub official_repository: String,
    pub notes: String,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct ModelFamily {
    pub id: String,
    pub publisher: String,
    pub family: String,
    pub description: String,
    pub variants: Vec<ModelVariant>,
}

pub fn load_catalog(path: &Path) -> anyhow::Result<Vec<ModelFamily>> {
    Ok(serde_json::from_str(&fs::read_to_string(path)?)?)
}
