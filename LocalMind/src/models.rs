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
    // Large I/O buffers belong on the heap: Windows worker/test threads have
    // relatively small default stacks, and nested 1 MB stack frames can overflow.
    let mut buffer = vec![0_u8; 1024 * 1024];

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

/// A model is considered selectable only when it looks like a complete GGUF file.
/// Full SHA-256 verification is performed by the downloader, not on every UI frame.
pub fn is_model_file_ready(path: &std::path::Path) -> bool {
    let Ok(metadata) = std::fs::metadata(path) else { return false; };
    if !metadata.is_file() || metadata.len() < 1024 * 1024 {
        return false;
    }

    let mut magic = [0_u8; 4];
    File::open(path)
        .and_then(|mut file| file.read_exact(&mut magic))
        .is_ok()
        && &magic == b"GGUF"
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

fn panic_message(payload: &(dyn std::any::Any + Send)) -> String {
    if let Some(message) = payload.downcast_ref::<String>() {
        message.clone()
    } else if let Some(message) = payload.downcast_ref::<&str>() {
        (*message).to_owned()
    } else {
        "unknown downloader panic".to_owned()
    }
}

fn append_download_log(folder: &std::path::Path, message: &str) {
    use std::io::Write as _;
    let Some(parent) = folder.parent() else { return; };
    let path = parent.join("download.log");
    if let Ok(mut file) = std::fs::OpenOptions::new().create(true).append(true).open(path) {
        let now = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|duration| duration.as_secs())
            .unwrap_or_default();
        let _ = writeln!(file, "[{now}] {message}");
        let _ = file.flush();
    }
}

fn download_model_inner(
    model: &ModelVariant,
    folder: &std::path::Path,
    tx: &Sender<DownloadEvent>,
) -> anyhow::Result<PathBuf> {
    std::fs::create_dir_all(folder)?;

    let target = folder.join(&model.filename);
    let partial = folder.join(format!("{}.part", model.filename));

    // Reuse an already complete verified file. Remove only an invalid target;
    // keep partial downloads so that the next attempt can resume them.
    if target.is_file() {
        let existing_sha = sha256_file(&target)?;
        if existing_sha.eq_ignore_ascii_case(&model.sha256) {
            return Ok(target);
        }
        append_download_log(folder, &format!(
            "Existing target failed SHA-256 and will be replaced: {} (actual {})",
            model.filename, existing_sha
        ));
        std::fs::remove_file(&target)?;
    }

    let mut existing = partial.metadata().map(|metadata| metadata.len()).unwrap_or(0);
    let client = reqwest::blocking::Client::builder()
        .user_agent("LocalMind/0.1")
        .connect_timeout(std::time::Duration::from_secs(30))
        .timeout(std::time::Duration::from_secs(60 * 60))
        .build()?;

    let mut response = {
        let mut request = client.get(&model.url);
        if existing > 0 {
            request = request.header(reqwest::header::RANGE, format!("bytes={existing}-"));
        }
        request.send()?
    };

    // If the server cannot honour the stored range, discard the stale partial
    // file and retry from byte zero.
    if response.status() == reqwest::StatusCode::RANGE_NOT_SATISFIABLE && existing > 0 {
        drop(response);
        std::fs::remove_file(&partial)?;
        existing = 0;
        response = client.get(&model.url).send()?;
    }

    if !response.status().is_success() {
        anyhow::bail!("Download server returned HTTP {}", response.status());
    }

    let mut append = existing > 0 && response.status() == reqwest::StatusCode::PARTIAL_CONTENT;
    if append {
        let content_range = response.headers()
            .get(reqwest::header::CONTENT_RANGE)
            .and_then(|value| value.to_str().ok());
        if !content_range_starts_at(content_range, existing) {
            drop(response);
            std::fs::remove_file(&partial)?;
            existing = 0;
            response = client.get(&model.url).send()?;
            if !response.status().is_success() {
                anyhow::bail!("Restarted download returned HTTP {}", response.status());
            }
            append = false;
        }
    }

    if response.status() == reqwest::StatusCode::PARTIAL_CONTENT && !append {
        anyhow::bail!("Server returned HTTP 206 without a valid resume range");
    }

    let approximate_total = (model.size_gb.max(0.01) as f64 * 1_000_000_000.0) as u64;
    let total = response.content_length()
        .map(|length| length.saturating_add(if append { existing } else { 0 }))
        .or(Some(approximate_total));

    let mut file = if append {
        std::fs::OpenOptions::new().append(true).open(&partial)?
    } else {
        std::fs::File::create(&partial)?
    };

    let mut done = if append { existing } else { 0 };
    let mut last_reported = done;
    // Keep the 1 MB streaming buffer off the worker thread's stack.
    let mut buffer = vec![0_u8; 1024 * 1024];

    loop {
        let read = response.read(&mut buffer)?;
        if read == 0 { break; }
        file.write_all(&buffer[..read])?;
        done = done.saturating_add(read as u64);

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
            "SHA-256 mismatch for {}. Expected {}, received {}. The incomplete file was removed.",
            model.filename, model.sha256, actual_sha256
        );
    }

    if target.is_file() {
        let existing_sha = sha256_file(&target)?;
        if existing_sha.eq_ignore_ascii_case(&model.sha256) {
            let _ = std::fs::remove_file(&partial);
            return Ok(target);
        }
        std::fs::remove_file(&target)?;
    }

    std::fs::rename(&partial, &target)?;
    Ok(target)
}

pub fn download_model(model: ModelVariant, folder: PathBuf, tx: Sender<DownloadEvent>) {
    std::thread::spawn(move || {
        append_download_log(&folder, &format!(
            "Starting download: {} from {}",
            model.filename, model.url
        ));

        let result = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
            download_model_inner(&model, &folder, &tx)
        }));

        match result {
            Ok(Ok(path)) => {
                append_download_log(&folder, &format!("Download completed: {}", path.display()));
                let _ = tx.send(DownloadEvent::Finished(path));
            }
            Ok(Err(error)) => {
                append_download_log(&folder, &format!("Download failed: {error:#}"));
                let _ = tx.send(DownloadEvent::Failed(format!("{error:#}")));
            }
            Err(payload) => {
                let message = panic_message(payload.as_ref());
                append_download_log(&folder, &format!("Downloader panic: {message}"));
                let _ = tx.send(DownloadEvent::Failed(format!("Downloader failed unexpectedly: {message}")));
            }
        }
    });
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::{
        io::{Cursor, Read as _, Write as _},
        net::TcpListener,
        thread::JoinHandle,
    };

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

    fn temporary_folder(label: &str) -> PathBuf {
        let path = std::env::temp_dir().join(format!(
            "localmind-{label}-{}",
            uuid::Uuid::new_v4()
        ));
        std::fs::create_dir_all(&path).expect("temporary folder should be created");
        path
    }

    fn test_model(url: String, data: &[u8]) -> ModelVariant {
        ModelVariant {
            id: "test-model".into(),
            display_name: "Test model".into(),
            filename: "test-model.gguf".into(),
            url,
            format: "GGUF".into(),
            quantization: "Q4_K_M".into(),
            size_gb: data.len() as f32 / 1_000_000_000.0,
            min_ram_gb: 1.0,
            min_vram_gb: 1.0,
            context: 1024,
            license: "test".into(),
            official_repository: "https://huggingface.co/test/model".into(),
            notes: "test".into(),
            notes_en: "test".into(),
            sha256: format!("{:x}", Sha256::digest(data)),
            mmproj: None,
        }
    }

    fn mock_http_server(data: Vec<u8>, range_start: Option<usize>) -> (String, JoinHandle<String>) {
        let listener = TcpListener::bind("127.0.0.1:0").expect("local test server should bind");
        let address = listener.local_addr().expect("local server address");
        let handle = std::thread::spawn(move || {
            let (mut stream, _) = listener.accept().expect("client should connect");
            let mut request = Vec::new();
            let mut byte = [0_u8; 1];
            while !request.ends_with(b"\r\n\r\n") {
                if stream.read(&mut byte).expect("request read") == 0 { break; }
                request.push(byte[0]);
                if request.len() > 16 * 1024 { break; }
            }
            let request_text = String::from_utf8_lossy(&request).to_string();
            let (status, body, range_header) = if let Some(start) = range_start {
                let body = data[start..].to_vec();
                let end = data.len().saturating_sub(1);
                (
                    "206 Partial Content",
                    body,
                    format!("Content-Range: bytes {start}-{end}/{}\r\n", data.len()),
                )
            } else {
                ("200 OK", data.clone(), String::new())
            };
            write!(
                stream,
                "HTTP/1.1 {status}\r\nContent-Length: {}\r\n{range_header}Connection: close\r\n\r\n",
                body.len()
            ).expect("response headers");
            stream.write_all(&body).expect("response body");
            request_text
        });
        (format!("http://{address}/model.gguf"), handle)
    }

    #[test]
    fn completes_a_model_download_and_verifies_its_checksum() {
        let bytes = b"GGUF-local-model-test-payload".to_vec();
        let (url, server) = mock_http_server(bytes.clone(), None);
        let folder = temporary_folder("download");
        let model = test_model(url, &bytes);
        let (tx, _rx) = std::sync::mpsc::channel();

        let path = download_model_inner(&model, &folder, &tx)
            .expect("valid HTTP model download should succeed");
        server.join().expect("test server should finish");

        assert_eq!(std::fs::read(&path).expect("downloaded file"), bytes);
        assert!(!folder.join("test-model.gguf.part").exists());
        let _ = std::fs::remove_dir_all(folder);
    }

    #[test]
    fn resumes_a_partial_model_download_from_the_saved_offset() {
        let bytes = b"GGUF-resumable-model-payload".to_vec();
        let split = 8;
        let (url, server) = mock_http_server(bytes.clone(), Some(split));
        let folder = temporary_folder("resume");
        std::fs::write(folder.join("test-model.gguf.part"), &bytes[..split])
            .expect("partial file should be written");
        let model = test_model(url, &bytes);
        let (tx, _rx) = std::sync::mpsc::channel();

        let path = download_model_inner(&model, &folder, &tx)
            .expect("resumed HTTP download should succeed");
        let request = server.join().expect("test server should finish");

        assert!(request.to_ascii_lowercase().contains(&format!("range: bytes={split}-")));
        assert_eq!(std::fs::read(&path).expect("resumed file"), bytes);
        let _ = std::fs::remove_dir_all(folder);
    }

    #[test]
    fn reuses_an_existing_file_only_when_its_checksum_matches() {
        let bytes = b"GGUF-existing-complete-model".to_vec();
        let folder = temporary_folder("existing");
        let target = folder.join("test-model.gguf");
        std::fs::write(&target, &bytes).expect("existing model should be written");
        let model = test_model("http://127.0.0.1:1/unreachable".into(), &bytes);
        let (tx, _rx) = std::sync::mpsc::channel();

        let reused = download_model_inner(&model, &folder, &tx)
            .expect("existing verified file should be reused");
        assert_eq!(reused, target);
        assert_eq!(std::fs::read(&reused).expect("existing model"), bytes);
        let _ = std::fs::remove_dir_all(folder);
    }

    #[test]
    fn removes_a_bad_checksum_partial_file_instead_of_installing_it() {
        let bytes = b"GGUF-correct-model-payload".to_vec();
        let wrong_bytes = b"GGUF-wrong-model-payload".to_vec();
        let (url, server) = mock_http_server(wrong_bytes, None);
        let folder = temporary_folder("bad-checksum");
        let mut model = test_model(url, &bytes);
        model.sha256 = format!("{:x}", Sha256::digest(&bytes));
        let (tx, _rx) = std::sync::mpsc::channel();

        assert!(download_model_inner(&model, &folder, &tx).is_err());
        server.join().expect("test server should finish");
        assert!(!folder.join("test-model.gguf").exists());
        assert!(!folder.join("test-model.gguf.part").exists());
        let _ = std::fs::remove_dir_all(folder);
    }
}
