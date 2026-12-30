use crate::catalog::ModelVariant;
use sha2::{Digest, Sha256};
use std::{
    fs::File,
    io::{Read, Write},
    path::PathBuf,
    sync::mpsc::Sender,
};

const PROGRESS_INTERVAL_BYTES: u64 = 4 * 1024 * 1024;

#[derive(Clone, Debug)]
pub enum DownloadEvent {
    Progress(u64, Option<u64>),
    Verifying,
    Finished(PathBuf),
    Failed(String),
}

fn sha256_reader<R: Read>(mut reader: R) -> anyhow::Result<String> {
    let mut hasher = Sha256::new();
    let mut buffer = [0_u8; 1024 * 1024];

    loop {
        let read = reader.read(&mut buffer)?;
        if read == 0 {
            break;
        }
        hasher.update(&buffer[..read]);
    }

    Ok(format!("{:x}", hasher.finalize()))
}

fn sha256_file(path: &std::path::Path) -> anyhow::Result<String> {
    sha256_reader(File::open(path)?)
}

fn content_range_starts_at(header: Option<&str>, expected_start: u64) -> bool {
    let Some(value) = header else {
        return false;
    };
    let Some(range) = value.strip_prefix("bytes ") else {
        return false;
    };
    let Some(start) = range.split('-').next() else {
        return false;
    };

    start.parse::<u64>().ok() == Some(expected_start)
}

pub fn download_model(model: ModelVariant, folder: PathBuf, tx: Sender<DownloadEvent>) {
    std::thread::spawn(move || {
        let result = (|| -> anyhow::Result<PathBuf> {
            std::fs::create_dir_all(&folder)?;

            let target = folder.join(&model.filename);
            let partial = folder.join(format!("{}.part", model.filename));
            let mut existing = partial.metadata().map(|metadata| metadata.len()).unwrap_or(0);

            let client = reqwest::blocking::Client::builder()
                .user_agent("LocalMind/0.1")
                .connect_timeout(std::time::Duration::from_secs(20))
                .timeout(std::time::Duration::from_secs(60 * 60))
                .build()?;

            let mut request = client.get(&model.url);
            if existing > 0 {
                request = request.header(reqwest::header::RANGE, format!("bytes={existing}-"));
            }
            let mut response = request.send()?;

            // A stale partial file can be larger than the current remote file.
            // In that case the server returns 416; discard it and restart cleanly.
            if response.status() == reqwest::StatusCode::RANGE_NOT_SATISFIABLE && existing > 0 {
                drop(response);
                std::fs::remove_file(&partial)?;
                existing = 0;
                response = client.get(&model.url).send()?;
            }

            if !response.status().is_success() {
                anyhow::bail!("HTTP {}", response.status());
            }

            let mut append = existing > 0 && response.status() == reqwest::StatusCode::PARTIAL_CONTENT;

            if append {
                let content_range = response.headers()
                    .get(reqwest::header::CONTENT_RANGE)
                    .and_then(|value| value.to_str().ok());
                if !content_range_starts_at(content_range, existing) {
                    // Do not append a response that starts at an unexpected byte.
                    drop(response);
                    std::fs::remove_file(&partial)?;
                    existing = 0;
                    response = client.get(&model.url).send()?;
                    if !response.status().is_success() {
                        anyhow::bail!("HTTP {}", response.status());
                    }
                    append = false;
                }
            }

            if response.status() == reqwest::StatusCode::PARTIAL_CONTENT && !append {
                anyhow::bail!("Server returned partial content without a valid resume range");
            }

            let total = response.content_length().map(|length| length + if append { existing } else { 0 });
            let mut file = if append {
                std::fs::OpenOptions::new().append(true).open(&partial)?
            } else {
                File::create(&partial)?
            };

            let mut done = if append { existing } else { 0 };
            let mut last_reported = done;
            let mut buffer = [0_u8; 1024 * 1024];

            loop {
                let read = response.read(&mut buffer)?;
                if read == 0 {
                    break;
                }

                file.write_all(&buffer[..read])?;
                done += read as u64;

                if done.saturating_sub(last_reported) >= PROGRESS_INTERVAL_BYTES {
                    let _ = tx.send(DownloadEvent::Progress(done, total));
                    last_reported = done;
                }
            }

            file.sync_all()?;
            drop(file);
            let _ = tx.send(DownloadEvent::Progress(done, total));
            let _ = tx.send(DownloadEvent::Verifying);

            let actual_sha256 = sha256_file(&partial)?;
            if !actual_sha256.eq_ignore_ascii_case(&model.sha256) {
                let _ = std::fs::remove_file(&partial);
                anyhow::bail!(
                    "SHA-256 mismatch. Expected {}, received {}. The partial file was removed.",
                    model.sha256,
                    actual_sha256
                );
            }

            if target.exists() {
                anyhow::bail!("A file with this model name already exists: {}", target.display());
            }

            std::fs::rename(&partial, &target)?;
            Ok(target)
        })();

        match result {
            Ok(path) => {
                let _ = tx.send(DownloadEvent::Finished(path));
            }
            Err(error) => {
                let _ = tx.send(DownloadEvent::Failed(error.to_string()));
            }
        }
    });
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Cursor;

    #[test]
    fn sha256_reader_matches_known_digest() {
        let actual = sha256_reader(Cursor::new(b"hello")).expect("hashing must succeed");
        assert_eq!(
            actual,
            "2cf24dba5fb0a30e26e83b2ac5b9e29e1b161e5c1fa7425e73043362938b9824"
        );
    }

    #[test]
    fn resume_range_is_accepted_only_at_exact_offset() {
        assert!(content_range_starts_at(Some("bytes 100-199/1000"), 100));
        assert!(!content_range_starts_at(Some("bytes 99-199/1000"), 100));
        assert!(!content_range_starts_at(None, 100));
        assert!(!content_range_starts_at(Some("items 100-199/1000"), 100));
    }
}
