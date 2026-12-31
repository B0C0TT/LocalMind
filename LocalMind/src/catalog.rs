use serde::{Deserialize, Serialize};
use std::{
    collections::HashSet,
    fs,
    path::{Path, PathBuf},
};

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
    pub notes_en: String,
    pub sha256: String,
    /// Optional llama.cpp multimodal projector. Models without this field are text-only.
    #[serde(default)]
    pub mmproj: Option<MmprojAsset>,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct MmprojAsset {
    pub filename: String,
    pub url: String,
    pub sha256: String,
    pub size_gb: f32,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct ModelFamily {
    pub id: String,
    pub publisher: String,
    pub family: String,
    pub description: String,
    pub description_en: String,
    pub variants: Vec<ModelVariant>,
}

pub fn load_catalog(path: &Path) -> anyhow::Result<Vec<ModelFamily>> {
    let source = fs::read_to_string(path)?;
    let families: Vec<ModelFamily> = serde_json::from_str(&source)?;
    validate_catalog(&families)?;
    Ok(families)
}

pub fn validate_catalog(families: &[ModelFamily]) -> anyhow::Result<()> {
    anyhow::ensure!(!families.is_empty(), "Model catalogue is empty");

    let mut family_ids = HashSet::new();
    let mut model_ids = HashSet::new();
    let mut filenames = HashSet::new();

    for family in families {
        anyhow::ensure!(
            !family.id.trim().is_empty() && family_ids.insert(family.id.as_str()),
            "Empty or duplicate model family id: {}",
            family.id
        );
        anyhow::ensure!(!family.variants.is_empty(), "Model family {} has no variants", family.id);

        for model in &family.variants {
            anyhow::ensure!(
                !model.id.trim().is_empty() && model_ids.insert(model.id.as_str()),
                "Empty or duplicate model id: {}",
                model.id
            );
            anyhow::ensure!(
                !model.filename.trim().is_empty()
                    && !model.filename.contains('/')
                    && !model.filename.contains('\\')
                    && PathBuf::from(&model.filename).file_name().and_then(|name| name.to_str())
                        == Some(model.filename.as_str())
                    && model.filename.to_ascii_lowercase().ends_with(".gguf")
                    && filenames.insert(model.filename.as_str()),
                "Invalid or duplicate GGUF filename: {}",
                model.filename
            );
            anyhow::ensure!(
                model.url.starts_with("https://huggingface.co/")
                    && model.official_repository.starts_with("https://huggingface.co/"),
                "Model {} must use an HTTPS Hugging Face URL and repository",
                model.id
            );
            anyhow::ensure!(
                model.sha256.len() == 64
                    && model.sha256.bytes().all(|byte| byte.is_ascii_hexdigit()),
                "Model {} has an invalid SHA-256 checksum",
                model.id
            );
            anyhow::ensure!(
                model.size_gb.is_finite()
                    && model.size_gb > 0.0
                    && model.min_ram_gb.is_finite()
                    && model.min_ram_gb > 0.0
                    && model.min_vram_gb.is_finite()
                    && model.min_vram_gb > 0.0
                    && model.context >= 512,
                "Model {} has invalid hardware requirements",
                model.id
            );
            if let Some(projector) = &model.mmproj {
                anyhow::ensure!(
                    !projector.filename.trim().is_empty()
                        && !projector.filename.contains('/')
                        && !projector.filename.contains('\\')
                        && PathBuf::from(&projector.filename).file_name().and_then(|name| name.to_str())
                            == Some(projector.filename.as_str())
                        && projector.filename.to_ascii_lowercase().ends_with(".gguf")
                        && filenames.insert(projector.filename.as_str()),
                    "Invalid or duplicate mmproj filename for model {}: {}",
                    model.id,
                    projector.filename
                );
                anyhow::ensure!(
                    projector.url.starts_with("https://huggingface.co/"),
                    "Model {} mmproj must use an HTTPS Hugging Face URL",
                    model.id
                );
                anyhow::ensure!(
                    projector.sha256.len() == 64
                        && projector.sha256.bytes().all(|byte| byte.is_ascii_hexdigit())
                        && projector.size_gb.is_finite()
                        && projector.size_gb > 0.0,
                    "Model {} has invalid mmproj metadata",
                    model.id
                );
            }
            anyhow::ensure!(
                !model.display_name.trim().is_empty()
                    && !model.notes.trim().is_empty()
                    && !model.notes_en.trim().is_empty()
                    && !model.license.trim().is_empty(),
                "Model {} is missing catalogue metadata",
                model.id
            );
        }
    }

    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn bundled_catalogue_is_valid_and_has_multiple_families() {
        let families: Vec<ModelFamily> =
            serde_json::from_str(include_str!("../catalog/models.json"))
                .expect("bundled model catalogue must be valid JSON");

        validate_catalog(&families).expect("all model entries must pass validation");

        let model_count: usize = families.iter().map(|family| family.variants.len()).sum();
        assert!(families.len() >= 10, "expected a broad set of model families");
        assert!(model_count >= 20, "expected at least twenty catalogue variants");
    }
}
