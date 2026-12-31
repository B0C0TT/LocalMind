use anyhow::{Context, Result};
use serde_json::json;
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

#[derive(Debug)]
pub enum EngineReply {
    Answer(String),
    StartError(String),
    GenerationError(String),
}

pub enum EngineCommand {
    Ask {
        runtime: PathBuf,
        model: PathBuf,
        prompt: String,
        reply: Sender<EngineReply>,
    },
}

/// A single worker owns llama-server for the whole application lifetime.
/// Reusing the process avoids paying the model-load cost for every message.
pub fn spawn_engine_worker() -> Sender<EngineCommand> {
    let (tx, rx): (Sender<EngineCommand>, Receiver<EngineCommand>) = mpsc::channel();

    thread::spawn(move || {
        let mut engine = LocalEngine::new();
        let mut loaded_model: Option<PathBuf> = None;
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
                EngineCommand::Ask { runtime, model, prompt, reply } => {
                    if loaded_model.as_ref() != Some(&model) || !engine.is_running() {
                        engine.stop();

                        match engine.start(&runtime, &model) {
                            Ok(()) => {
                                loaded_model = Some(model.clone());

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

                    let result = match engine.ask(&prompt) {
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

    pub fn start(&mut self, runtime: &Path, model: &Path) -> Result<()> {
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

            match self.start_candidate(&exe, model, use_cuda) {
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

    fn start_candidate(&mut self, exe: &Path, model: &Path, use_cuda: bool) -> Result<()> {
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

    pub fn ask(&self, prompt: &str) -> Result<String> {
        let body = json!({
            "model": "local",
            "messages": [{"role": "user", "content": prompt}],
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
