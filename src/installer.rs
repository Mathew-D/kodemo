//! Download helpers with live progress, used by the setup wizard, Settings and
//! the AI panel. All downloads are user-local; no root is required.

use crate::settings::home_dir;
use std::fs;
use std::io::{Read, Write};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::mpsc::{channel, Receiver, Sender};
use std::thread;
use std::time::{Duration, Instant};

const HF_INSTRUCT: &str =
    "https://huggingface.co/Qwen/Qwen2.5-Coder-0.5B-Instruct-GGUF/resolve/main/";

/// The official Qwen organization published an Instruct GGUF for 0.5B but not
/// a base GGUF, so the code-only FIM model comes from bartowski's conversion of
/// Qwen/Qwen2.5-Coder-0.5B. The local filename stays Kodemo's stable name.
fn model_mirrors(instruct: bool, name: &str, quant: &str) -> Vec<String> {
    if instruct {
        return vec![
            format!("{HF_INSTRUCT}{name}"),
            format!("https://hf-mirror.com/Qwen/Qwen2.5-Coder-0.5B-Instruct-GGUF/resolve/main/{name}"),
            format!(
                "https://modelscope.cn/models/Qwen/Qwen2.5-Coder-0.5B-Instruct-GGUF/resolve/master/{name}"
            ),
        ];
    }
    let file = if quant == "q4_0" {
        "Qwen2.5-Coder-0.5B-Q4_0.gguf"
    } else {
        "Qwen2.5-Coder-0.5B-Q4_K_M.gguf"
    };
    let mut mirrors = vec![
        format!("https://huggingface.co/bartowski/Qwen2.5-Coder-0.5B-GGUF/resolve/main/{file}"),
        format!("https://hf-mirror.com/bartowski/Qwen2.5-Coder-0.5B-GGUF/resolve/main/{file}"),
    ];
    if quant != "q4_0" {
        mirrors.push(
            "https://huggingface.co/AIronMind/Qwen2.5-Coder-0.5B-Q4_K_M-GGUF/resolve/main/qwen2.5-coder-0.5b-q4_k_m.gguf"
                .to_owned(),
        );
    }
    mirrors
}

#[derive(Clone, Debug)]
pub struct Progress {
    pub fraction: f32,
    pub message: String,
}

#[derive(Debug)]
pub enum Event {
    Progress(Progress),
    Done(PathBuf),
    Failed(String),
}

pub struct InstallJob {
    rx: Receiver<Event>,
    pub progress: f32,
    pub message: String,
    pub done: Option<Result<PathBuf, String>>,
}

impl InstallJob {
    fn new(rx: Receiver<Event>, message: &str) -> Self {
        Self {
            rx,
            progress: 0.0,
            message: message.to_owned(),
            done: None,
        }
    }

    /// Drain worker events. Returns true while the call changed the UI state.
    pub fn poll(&mut self) -> bool {
        let mut changed = false;
        while let Ok(event) = self.rx.try_recv() {
            changed = true;
            match event {
                Event::Progress(progress) => {
                    self.progress = progress.fraction.clamp(0.0, 1.0);
                    self.message = progress.message;
                }
                Event::Done(path) => {
                    self.progress = 1.0;
                    self.done = Some(Ok(path));
                }
                Event::Failed(err) => {
                    self.done = Some(Err(err));
                }
            }
        }
        changed
    }

    pub fn finished(&self) -> bool {
        self.done.is_some()
    }
}

pub fn spawn_model(quant: &str, instruct: bool) -> InstallJob {
    let (tx, rx) = channel();
    let quant = if quant == "q4_0" { "q4_0" } else { "q4_k_m" }.to_owned();
    let label = if instruct { "Instruct chat model" } else { "Qwen Coder model" };
    thread::Builder::new()
        .name("kodemo-model-install".to_owned())
        .spawn(move || {
            let result = download_model(&quant, instruct, &tx);
            let _ = tx.send(match result {
                Ok(path) => Event::Done(path),
                Err(err) => Event::Failed(err),
            });
        })
        .ok();
    InstallJob::new(rx, &format!("Preparing the {label} download…"))
}

pub fn spawn_llama() -> InstallJob {
    let (tx, rx) = channel();
    thread::Builder::new()
        .name("kodemo-llama-install".to_owned())
        .spawn(move || {
            let result = download_llama(&tx);
            let _ = tx.send(match result {
                Ok(path) => Event::Done(path),
                Err(err) => Event::Failed(err),
            });
        })
        .ok();
    InstallJob::new(rx, "Finding the fastest llama.cpp mirror…")
}

pub fn download_model(
    quant: &str,
    instruct: bool,
    tx: &Sender<Event>,
) -> Result<PathBuf, String> {
    let name = if instruct {
        format!("qwen2.5-coder-0.5b-instruct-{quant}.gguf")
    } else {
        format!("qwen2.5-coder-0.5b-{quant}.gguf")
    };
    let dir = home_dir().join(".local/share/kodemo/models");
    fs::create_dir_all(&dir).map_err(|e| format!("model folder: {e}"))?;
    let target = dir.join(&name);
    if fs::metadata(&target).map(|m| m.len()).unwrap_or(0) > 100_000_000 {
        let _ = tx.send(Event::Progress(Progress {
            fraction: 1.0,
            message: "Model already installed.".to_owned(),
        }));
        return Ok(target);
    }
    let urls = model_mirrors(instruct, &name, quant);
    let fastest_url = fastest(&urls);
    // Try the fastest mirror first, then every other one, so a single broken
    // mirror cannot fail the install.
    let mut ordered: Vec<String> = fastest_url.iter().cloned().collect();
    ordered.extend(urls.iter().filter(|url| Some(*url) != fastest_url.as_ref()).cloned());
    let partial = target.with_extension("gguf.part");
    let mut last_error = String::from(
        "None of the Qwen mirrors answered. Check your connection or download the GGUF manually.",
    );
    for url in &ordered {
        let _ = tx.send(Event::Progress(Progress {
            fraction: 0.01,
            message: format!("Downloading from {}", mirror_label(url)),
        }));
        match download_to(url, &partial, tx, 0.02, 0.98, "Downloading Qwen 0.5B") {
            Ok(()) if gguf_is_valid(&partial) => {
                fs::rename(&partial, &target)
                    .map_err(|e| format!("move model into place: {e}"))?;
                return Ok(target);
            }
            Ok(()) => {
                last_error =
                    "The downloaded file is not a valid GGUF model.".to_owned();
            }
            Err(err) => last_error = err,
        }
        let _ = fs::remove_file(&partial);
    }
    Err(last_error)
}

pub fn download_llama(tx: &Sender<Event>) -> Result<PathBuf, String> {
    let arch = if cfg!(target_arch = "aarch64") { "arm64" } else { "x64" };
    let asset_name = format!("llama-bin-ubuntu-{arch}.tar.gz");
    let _ = tx.send(Event::Progress(Progress {
        fraction: 0.02,
        message: "Checking llama.cpp releases…".to_owned(),
    }));
    let raw = Command::new("curl")
        .args([
            "-fsSL",
            "--connect-timeout",
            "12",
            "--max-time",
            "30",
            "https://api.github.com/repos/ggml-org/llama.cpp/releases?per_page=4",
        ])
        .output()
        .map_err(|e| format!("curl is required to install llama.cpp: {e}"))?;
    if !raw.status.success() {
        return Err("Could not read the llama.cpp releases.".to_owned());
    }
    let json: serde_json::Value =
        serde_json::from_slice(&raw.stdout).map_err(|e| format!("release JSON: {e}"))?;
    let url = json
        .as_array()
        .into_iter()
        .flatten()
        .flat_map(|release| {
            release
                .get("assets")
                .and_then(serde_json::Value::as_array)
                .into_iter()
                .flatten()
        })
        .filter_map(|asset| asset.get("browser_download_url")?.as_str())
        .find(|url| url.ends_with(&asset_name) || url.contains(&format!("ubuntu-{arch}.tar.gz")))
        .ok_or_else(|| "No matching llama.cpp Ubuntu build was found.".to_owned())?
        .to_owned();
    let tmp = home_dir().join(".cache/kodemo/llama-install.tar.gz");
    if let Some(parent) = tmp.parent() {
        fs::create_dir_all(parent).map_err(|e| format!("cache folder: {e}"))?;
    }
    download_to(&url, &tmp, tx, 0.05, 0.82, "Downloading llama.cpp")?;
    let _ = tx.send(Event::Progress(Progress {
        fraction: 0.86,
        message: "Extracting llama.cpp…".to_owned(),
    }));
    let unpack = home_dir().join(".cache/kodemo/llama-unpack");
    let _ = fs::remove_dir_all(&unpack);
    fs::create_dir_all(&unpack).map_err(|e| format!("unpack folder: {e}"))?;
    let status = Command::new("tar")
        .args(["-xzf"])
        .arg(&tmp)
        .arg("-C")
        .arg(&unpack)
        .status()
        .map_err(|e| format!("tar: {e}"))?;
    if !status.success() {
        return Err("Could not extract the llama.cpp archive.".to_owned());
    }
    let server = find_file(&unpack, "llama-server")
        .ok_or_else(|| "The llama.cpp archive did not contain llama-server.".to_owned())?;
    let source = server
        .parent()
        .ok_or_else(|| "Invalid llama.cpp archive layout.".to_owned())?
        .to_path_buf();
    let dest = home_dir().join(".local/share/kodemo/llama");
    if dest.exists() {
        fs::remove_dir_all(&dest).map_err(|e| format!("replace old llama.cpp: {e}"))?;
    }
    fs::create_dir_all(&dest).map_err(|e| format!("llama folder: {e}"))?;
    let copied = Command::new("cp")
        .arg("-a")
        .arg(format!("{}/.", source.display()))
        .arg(&dest)
        .status()
        .map_err(|e| format!("copy llama.cpp: {e}"))?;
    if !copied.success() {
        return Err("Could not install the llama.cpp files.".to_owned());
    }
    let _ = fs::remove_file(&tmp);
    let _ = fs::remove_dir_all(&unpack);
    let installed = dest.join("llama-server");
    if !installed.is_file() {
        return Err("llama-server was not installed correctly.".to_owned());
    }
    let _ = tx.send(Event::Progress(Progress {
        fraction: 1.0,
        message: "llama.cpp installed.".to_owned(),
    }));
    Ok(installed)
}

fn fastest(urls: &[String]) -> Option<String> {
    let (tx, rx) = channel();
    for url in urls {
        let url = url.clone();
        let tx = tx.clone();
        thread::spawn(move || {
            let started = Instant::now();
            let result = Command::new("curl")
                .args([
                    "-fsSIL",
                    "--connect-timeout",
                    "3",
                    "--max-time",
                    "7",
                    "-o",
                    "/dev/null",
                ])
                .arg(&url)
                .status();
            if result.map(|s| s.success()).unwrap_or(false) {
                let _ = tx.send((started.elapsed(), url));
            }
        });
    }
    drop(tx);
    let deadline = Instant::now() + Duration::from_secs(8);
    let mut best: Option<(Duration, String)> = None;
    while Instant::now() < deadline {
        match rx.recv_timeout(Duration::from_millis(250)) {
            Ok((time, url)) => {
                if best.as_ref().is_none_or(|(current, _)| time < *current) {
                    best = Some((time, url));
                }
                if best.as_ref().is_some_and(|(time, _)| *time < Duration::from_millis(350)) {
                    break;
                }
            }
            Err(std::sync::mpsc::RecvTimeoutError::Timeout) => {
                if best.is_some() && Instant::now() + Duration::from_millis(900) > deadline {
                    break;
                }
            }
            Err(std::sync::mpsc::RecvTimeoutError::Disconnected) => break,
        }
    }
    best.map(|(_, url)| url)
}

fn download_to(
    url: &str,
    target: &Path,
    tx: &Sender<Event>,
    from: f32,
    to: f32,
    label: &str,
) -> Result<(), String> {
    let mut child = Command::new("curl")
        .args([
            "-fL",
            "--retry",
            "2",
            "--connect-timeout",
            "20",
            "--progress-bar",
            "-o",
        ])
        .arg(target)
        .arg(url)
        .stdout(Stdio::null())
        .stderr(Stdio::piped())
        .spawn()
        .map_err(|e| format!("curl is required for downloads: {e}"))?;
    let mut stderr = child.stderr.take().ok_or("download progress unavailable")?;
    let mut buffer = [0u8; 1024];
    let mut carry = String::new();
    loop {
        let read = stderr.read(&mut buffer).map_err(|e| format!("download: {e}"))?;
        if read == 0 {
            break;
        }
        carry.push_str(&String::from_utf8_lossy(&buffer[..read]));
        if carry.len() > 512 {
            let keep = carry.len() - 512;
            carry.drain(..keep);
        }
        if let Some(percent) = carry.rfind('%').and_then(|end| {
            let start = carry[..end]
                .rfind(|ch: char| !ch.is_ascii_digit() && ch != '.')
                .map(|index| index + 1)
                .unwrap_or(0);
            carry[start..end].trim().parse::<f32>().ok()
        }) {
            let fraction = from + (to - from) * (percent / 100.0).clamp(0.0, 1.0);
            let _ = tx.send(Event::Progress(Progress {
                fraction,
                message: format!("{label} · {percent:.0}%"),
            }));
        }
        let _ = std::io::stdout().flush();
    }
    let status = child.wait().map_err(|e| format!("download wait: {e}"))?;
    if !status.success() {
        let _ = fs::remove_file(target);
        return Err(format!("Download failed ({status}). Try another mirror from Settings."));
    }
    Ok(())
}

fn find_file(root: &Path, name: &str) -> Option<PathBuf> {
    let mut stack = vec![root.to_path_buf()];
    while let Some(dir) = stack.pop() {
        let entries = fs::read_dir(dir).ok()?;
        for entry in entries.flatten() {
            let path = entry.path();
            if path.is_dir() {
                stack.push(path);
            } else if path.file_name().and_then(|n| n.to_str()) == Some(name) {
                return Some(path);
            }
        }
    }
    None
}

/// A real GGUF begins with the magic bytes `GGUF`. Checking this catches HTML
/// error pages and truncated downloads before they are installed.
pub fn gguf_is_valid(path: &Path) -> bool {
    let Ok(mut file) = fs::File::open(path) else {
        return false;
    };
    let mut magic = [0u8; 4];
    if file.read_exact(&mut magic).is_err() {
        return false;
    }
    &magic == b"GGUF" && fs::metadata(path).map(|m| m.len()).unwrap_or(0) > 100_000_000
}

fn mirror_label(url: &str) -> &str {
    if url.contains("hf-mirror") {
        "hf-mirror.com"
    } else if url.contains("modelscope") {
        "ModelScope"
    } else {
        "Hugging Face"
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn mirrors_cover_base_and_instruct() {
        assert_eq!(model_mirrors(false, "x.gguf", "q4_0").len(), 2);
        assert!(model_mirrors(false, "x.gguf", "q4_0")[0].contains("Q4_0"));
        assert!(model_mirrors(true, "x.gguf", "q4_0")[0].contains("Instruct"));
    }
}
