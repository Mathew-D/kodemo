//! Optional PHP development server with SQLite support and Adminer.
//!
//! The server is entirely user-local and only binds to 127.0.0.1. Adminer is
//! downloaded once into Kodemo's cache and served through a tiny router, so a
//! project's public document root is never polluted with tooling files.

use crate::settings::home_dir;
use std::fs;
use std::io::{Read, Write};
use std::net::{SocketAddr, TcpStream};
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::sync::atomic::{AtomicU8, AtomicU32, Ordering};
use std::sync::mpsc::{channel, Receiver};
use std::sync::Arc;
use std::thread;
use std::time::{Duration, Instant};

#[derive(Clone, Debug, PartialEq)]
pub enum PhpStatus {
    Off,
    Starting,
    Running,
    Failed(String),
}

/// What a starting server is doing right now, so the panel can show a real
/// progress bar instead of an indeterminate spinner during large downloads.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PhpStage {
    Idle,
    PhpDownload,
    PhpUnpack,
    AdminerDownload,
    Starting,
}

const STAGE_IDLE: u8 = 0;
const STAGE_PHP_DOWNLOAD: u8 = 1;
const STAGE_PHP_UNPACK: u8 = 2;
const STAGE_ADMINER_DOWNLOAD: u8 = 3;
const STAGE_STARTING: u8 = 4;

pub struct PhpServer {
    child: Option<Child>,
    rx: Option<Receiver<Result<(Child, u16), String>>>,
    pub status: PhpStatus,
    pub port: u16,
    pub root: Option<PathBuf>,
    pub adminer_path: PathBuf,
    stage: Arc<AtomicU8>,
    progress: Arc<AtomicU32>,
}

impl Default for PhpServer {
    fn default() -> Self {
        Self {
            child: None,
            rx: None,
            status: PhpStatus::Off,
            port: 8099,
            root: None,
            adminer_path: cache_dir().join("adminer.php"),
            stage: Arc::new(AtomicU8::new(STAGE_IDLE)),
            progress: Arc::new(AtomicU32::new(0)),
        }
    }
}

impl PhpServer {
    pub fn is_running(&self) -> bool {
        matches!(self.status, PhpStatus::Running)
    }

    pub fn install_stage(&self) -> PhpStage {
        match self.stage.load(Ordering::Relaxed) {
            STAGE_PHP_DOWNLOAD => PhpStage::PhpDownload,
            STAGE_PHP_UNPACK => PhpStage::PhpUnpack,
            STAGE_ADMINER_DOWNLOAD => PhpStage::AdminerDownload,
            STAGE_STARTING => PhpStage::Starting,
            _ => PhpStage::Idle,
        }
    }

    /// Progress of the current download stage, from 0.0 to 1.0.
    pub fn install_fraction(&self) -> f32 {
        self.progress.load(Ordering::Relaxed) as f32 / 1000.0
    }

    pub fn url(&self) -> String {
        format!("http://127.0.0.1:{}/__kodemo_adminer", self.port)
    }

    pub fn site_url(&self) -> String {
        format!("http://127.0.0.1:{}/", self.port)
    }
}

impl PhpServer {
    pub fn start(&mut self, root: PathBuf, port: u16) {
        if matches!(self.status, PhpStatus::Starting) {
            return;
        }
        self.stop();
        self.root = Some(root.clone());
        self.port = port;
        self.status = PhpStatus::Starting;
        self.stage.store(STAGE_STARTING, Ordering::Relaxed);
        self.progress.store(0, Ordering::Relaxed);
        let adminer = self.adminer_path.clone();
        let stage = Arc::clone(&self.stage);
        let progress = Arc::clone(&self.progress);
        let (tx, rx) = channel();
        self.rx = Some(rx);
        let _ = thread::Builder::new()
            .name("kodemo-php-server".to_owned())
            .spawn(move || {
                let result = spawn_server(&root, port, &adminer, &stage, &progress);
                let _ = tx.send(result);
            });
    }

    pub fn poll(&mut self) -> bool {
        // A server that dies after startup would otherwise keep its URL in the
        // WebView and surface WebKit's "connection refused" page.
        if matches!(self.status, PhpStatus::Running) {
            let exited = self
                .child
                .as_mut()
                .and_then(|child| child.try_wait().ok())
                .flatten();
            if let Some(code) = exited {
                self.child = None;
                self.status = PhpStatus::Failed(format!(
                    "The PHP server stopped unexpectedly ({code}). See {}",
                    cache_dir().join("php-server.log").display()
                ));
                return true;
            }
        }
        let Some(rx) = &self.rx else {
            return false;
        };
        let Ok(result) = rx.try_recv() else {
            return false;
        };
        self.rx = None;
        match result {
            Ok((child, port)) => {
                self.child = Some(child);
                self.port = port;
                self.status = PhpStatus::Running;
                self.stage.store(STAGE_IDLE, Ordering::Relaxed);
                self.progress.store(0, Ordering::Relaxed);
            }
            Err(err) => self.status = PhpStatus::Failed(err),
        }
        true
    }

    pub fn stop(&mut self) {
        if let Some(mut child) = self.child.take() {
            let _ = child.kill();
            let _ = child.wait();
        }
        self.rx = None;
        self.stage.store(STAGE_IDLE, Ordering::Relaxed);
        self.progress.store(0, Ordering::Relaxed);
        if !matches!(self.status, PhpStatus::Failed(_)) {
            self.status = PhpStatus::Off;
        }
    }
}

impl Drop for PhpServer {
    fn drop(&mut self) {
        self.stop();
    }
}

fn spawn_server(
    root: &Path,
    preferred_port: u16,
    adminer: &Path,
    stage: &AtomicU8,
    progress: &AtomicU32,
) -> Result<(Child, u16), String> {
    if !root.is_dir() {
        return Err("Open a workspace before starting the PHP server.".to_owned());
    }
    let php = ensure_php(stage, progress)?;
    ensure_adminer(adminer, stage, progress)?;
    stage.store(STAGE_STARTING, Ordering::Relaxed);
    progress.store(0, Ordering::Relaxed);
    let router = cache_dir().join("php-router.php");
    // Adminer loads its own `adminer.css` from the directory it is entered
    // from, not from the router. Since the router chdir's into the cache, a
    // stale copy left there by older Kodemo versions would override Adminer's
    // own (readable) stylesheet, so it is removed.
    let _ = fs::remove_file(cache_dir().join("adminer.css"));
    // Adminer is included with a scoped chdir so its relative assets resolve
    // beside its entry point.
    let router_source = format!(
        "<?php\n$uri = parse_url($_SERVER['REQUEST_URI'], PHP_URL_PATH);\n\
         if ($uri === '/__kodemo_adminer' || $uri === '/__kodemo_adminer/') {{\n\
         $cwd = getcwd();\n\
         chdir(dirname({:?}));\n\
         require {:?};\n\
         chdir($cwd);\n\
         return true;\n\
         }}\n\
         return false;\n",
        adminer, adminer
    );
    fs::create_dir_all(cache_dir()).map_err(|e| format!("PHP cache: {e}"))?;
    fs::write(&router, router_source).map_err(|e| format!("PHP router: {e}"))?;
    // Keep Adminer's session files inside Kodemo's cache; the distro default
    // (/var/lib/php/sessions) is often missing or not writable, and its
    // warnings corrupt Adminer's output and headers.
    let sessions = cache_dir().join("php-sessions");
    fs::create_dir_all(&sessions).map_err(|e| format!("PHP sessions: {e}"))?;
    let mut last_error = String::new();
    for port in preferred_port..preferred_port.saturating_add(16) {
        if TcpStream::connect(("127.0.0.1", port)).is_ok() {
            last_error = format!("port {port} is already in use");
            continue;
        }
        let log = fs::File::create(cache_dir().join("php-server.log"))
            .map_err(|e| format!("PHP log: {e}"))?;
        let log_err = log.try_clone().map_err(|e| format!("PHP log: {e}"))?;
        let session_arg = format!("session.save_path={}", sessions.display());
        let child = Command::new(&php)
            // The built-in server is single-threaded by default; WebKit opens
            // several connections for one page, which could stall Adminer long
            // enough to look like a refused connection.
            .env("PHP_CLI_SERVER_WORKERS", "4")
            .args([
                "-d",
                "display_errors=1",
                "-d",
                "log_errors=1",
                "-d",
                &session_arg,
                "-S",
                &format!("127.0.0.1:{port}"),
                "-t",
            ])
            .arg(root)
            .arg(&router)
            .stdin(Stdio::null())
            .stdout(Stdio::from(log))
            .stderr(Stdio::from(log_err))
            .spawn();
        match child {
            Ok(mut child) => {
                // A socket in LISTEN state is not enough: wait until PHP answers
                // an HTTP request, otherwise the WebView can be pointed at a
                // server that is still booting (WebKit's connection refused).
                let start = Instant::now();
                while start.elapsed() < Duration::from_secs(8) {
                    // Probe the exact page the WebView will load, not user
                    // code from the document root.
                    if http_status(port, "/__kodemo_adminer").is_some() {
                        return Ok((child, port));
                    }
                    if let Ok(Some(status)) = child.try_wait() {
                        return Err(format!(
                            "PHP exited while starting ({status}). See {}",
                            cache_dir().join("php-server.log").display()
                        ));
                    }
                    thread::sleep(Duration::from_millis(90));
                }
                let _ = child.kill();
                let _ = child.wait();
                return Err("PHP did not answer within 8 seconds.".to_owned());
            }
            Err(err) => return Err(format!("Could not start PHP: {err}")),
        }
    }
    Err(format!("Could not find a free PHP port: {last_error}"))
}

fn ensure_adminer(path: &Path, stage: &AtomicU8, progress: &AtomicU32) -> Result<(), String> {
    if adminer_is_valid(path) {
        return Ok(());
    }
    fs::create_dir_all(cache_dir()).map_err(|e| format!("Adminer cache: {e}"))?;
    let partial = path.with_extension("php.part");
    let mut last = String::new();
    for url in adminer_urls() {
        stage.store(STAGE_ADMINER_DOWNLOAD, Ordering::Relaxed);
        progress.store(0, Ordering::Relaxed);
        match download_to_file(&url, &partial, progress) {
            Ok(_) if adminer_is_valid(&partial) => {
                fs::rename(&partial, path).map_err(|e| format!("Adminer install: {e}"))?;
                return Ok(());
            }
            Ok(_) => last = "The Adminer download was incomplete.".to_owned(),
            Err(err) => last = err,
        }
        let _ = fs::remove_file(&partial);
    }
    Err(if last.is_empty() {
        "Could not download Adminer.".to_owned()
    } else {
        last
    })
}

fn adminer_is_valid(path: &Path) -> bool {
    if fs::metadata(path).map(|m| m.len()).unwrap_or(0) <= 200_000 {
        return false;
    }
    let mut head = [0u8; 5];
    fs::File::open(path)
        .and_then(|mut file| file.read_exact(&mut head))
        .is_ok()
        && &head == b"<?php"
}

/// Mirror list for Adminer: the official redirector, its English build, and
/// the asset attached to the latest GitHub release (resolved through the API so
/// the pinned filename keeps working as versions change).
fn adminer_urls() -> Vec<String> {
    let mut urls = vec![
        "https://www.adminer.org/latest.php".to_owned(),
        "https://www.adminer.org/latest-en.php".to_owned(),
    ];
    if let Some(url) = github_adminer_url() {
        if !urls.contains(&url) {
            urls.push(url);
        }
    }
    urls
}

fn github_adminer_url() -> Option<String> {
    let output = Command::new("curl")
        .args([
            "-fsSL",
            "--connect-timeout",
            "12",
            "--max-time",
            "25",
            "https://api.github.com/repos/vrana/adminer/releases/latest",
        ])
        .output()
        .ok()?;
    if !output.status.success() {
        return None;
    }
    let release: serde_json::Value = serde_json::from_slice(&output.stdout).ok()?;
    if let Some(assets) = release.get("assets").and_then(|assets| assets.as_array()) {
        for asset in assets {
            let name = asset
                .get("name")
                .and_then(|name| name.as_str())
                .unwrap_or_default();
            if name.starts_with("adminer-") && name.ends_with(".php") && !name.contains("-en") {
                if let Some(url) = asset.get("browser_download_url").and_then(|url| url.as_str()) {
                    return Some(url.to_owned());
                }
            }
        }
    }
    let tag = release.get("tag_name")?.as_str()?;
    let version = tag.trim_start_matches('v');
    Some(format!(
        "https://github.com/vrana/adminer/releases/download/{tag}/adminer-{version}.php"
    ))
}

fn find_program(name: &str) -> Option<PathBuf> {
    let paths = std::env::var_os("PATH")?;
    std::env::split_paths(&paths)
        .map(|dir| dir.join(name))
        .find(|path| path.is_file())
}

/// Path of the PHP runtime Kodemo downloads when the system has none.
fn bundled_php() -> PathBuf {
    cache_dir().join("php").join("php")
}

/// A system PHP when present, otherwise Kodemo's own static build. When neither
/// exists the runtime is downloaded once into the cache, so enabling the PHP
/// server never requires root or a manual package install.
fn ensure_php(stage: &AtomicU8, progress: &AtomicU32) -> Result<PathBuf, String> {
    if let Some(php) = find_program("php") {
        return Ok(php);
    }
    let bundled = bundled_php();
    if php_runs(&bundled) {
        return Ok(bundled);
    }
    install_php_runtime(stage, progress)?;
    if php_runs(&bundled) {
        Ok(bundled)
    } else {
        Err("The downloaded PHP runtime did not start.".to_owned())
    }
}

fn php_runs(binary: &Path) -> bool {
    binary.is_file()
        && Command::new(binary)
            .arg("-v")
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .status()
            .map(|status| status.success())
            .unwrap_or(false)
}

/// Download static-php-cli's self-contained PHP build (it bundles SQLite) and
/// unpack it next to Adminer in Kodemo's cache.
fn install_php_runtime(stage: &AtomicU8, progress: &AtomicU32) -> Result<(), String> {
    let dir = cache_dir().join("php");
    fs::create_dir_all(&dir).map_err(|e| format!("PHP runtime folder: {e}"))?;
    let archive = dir.join("php.tar.gz");
    let partial = dir.join("php.tar.gz.part");
    let mut last_error = String::new();
    for url in php_download_urls() {
        stage.store(STAGE_PHP_DOWNLOAD, Ordering::Relaxed);
        progress.store(0, Ordering::Relaxed);
        match download_to_file(&url, &partial, progress) {
            Ok(len) if len >= 15_000_000 => {
                fs::rename(&partial, &archive)
                    .map_err(|e| format!("PHP runtime download: {e}"))?;
                stage.store(STAGE_PHP_UNPACK, Ordering::Relaxed);
                progress.store(1000, Ordering::Relaxed);
                let unpacked = Command::new("tar")
                    .args(["-xzf"])
                    .arg(&archive)
                    .arg("-C")
                    .arg(&dir)
                    .status()
                    .map_err(|e| format!("tar is required to unpack PHP: {e}"))?;
                let _ = fs::remove_file(&archive);
                if !unpacked.success() {
                    last_error = "Could not unpack the PHP runtime.".to_owned();
                    continue;
                }
                // Archives hold `php` at the root; older ones use `php-8.x`.
                if !bundled_php().is_file() {
                    if let Some(found) = fs::read_dir(&dir).ok().and_then(|entries| {
                        entries.flatten().map(|entry| entry.path()).find(|path| {
                            path.file_name()
                                .and_then(|name| name.to_str())
                                .is_some_and(|name| name.starts_with("php") && !name.contains('.'))
                        })
                    }) {
                        let _ = fs::rename(found, bundled_php());
                    }
                }
                #[cfg(unix)]
                {
                    use std::os::unix::fs::PermissionsExt;
                    let _ = fs::set_permissions(
                        bundled_php(),
                        fs::Permissions::from_mode(0o755),
                    );
                }
                if php_runs(&bundled_php()) {
                    return Ok(());
                }
                last_error = "The downloaded PHP runtime did not start.".to_owned();
            }
            Ok(_) => {
                let _ = fs::remove_file(&partial);
                last_error = "The PHP runtime download was incomplete.".to_owned();
            }
            Err(err) => {
                let _ = fs::remove_file(&partial);
                last_error = err;
            }
        }
    }
    Err(if last_error.is_empty() {
        "Could not download PHP.".to_owned()
    } else {
        last_error
    })
}

const STATIC_PHP_LIST: &str = "https://dl.static-php.dev/static-php-cli/bulk/";
const STATIC_PHP_FALLBACK: &str = "php-8.4.23-cli-linux";

/// Newest 8.4 CLI build for this architecture, falling back to a known good
/// release when the directory listing cannot be read.
fn php_download_urls() -> Vec<String> {
    let arch = if cfg!(target_arch = "aarch64") {
        "aarch64"
    } else {
        "x86_64"
    };
    let mut urls = Vec::new();
    let listing = Command::new("curl")
        .args(["-fsSL", "--connect-timeout", "12", "--max-time", "25"])
        .arg(STATIC_PHP_LIST)
        .output()
        .ok()
        .filter(|output| output.status.success())
        .map(|output| String::from_utf8_lossy(&output.stdout).into_owned());
    if let Some(listing) = listing {
        let suffix = format!("-cli-linux-{arch}.tar.gz");
        let mut best: Option<((u32, u32, u32), String)> = None;
        for part in listing.split("php-8.4.").skip(1) {
            let Some(name) = part.split(['"', '<', '\'']).next() else {
                continue;
            };
            let full = format!("php-8.4.{name}");
            let Some(version) = full.strip_prefix("php-8.4.").and_then(|rest| rest.strip_suffix(&suffix)) else {
                continue;
            };
            let mut numbers = version.split('.').filter_map(|n| n.parse::<u32>().ok());
            let key = (
                numbers.next().unwrap_or(0),
                numbers.next().unwrap_or(0),
                numbers.next().unwrap_or(0),
            );
            if best.as_ref().is_none_or(|(current, _)| key > *current) {
                best = Some((key, format!("{STATIC_PHP_LIST}{full}")));
            }
        }
        if let Some((_, url)) = best {
            urls.push(url);
        }
    }
    let fallback = format!("{STATIC_PHP_LIST}{STATIC_PHP_FALLBACK}-{arch}.tar.gz");
    if !urls.contains(&fallback) {
        urls.push(fallback);
    }
    urls
}

fn cache_dir() -> PathBuf {
    let base = std::env::var("XDG_CACHE_HOME")
        .map(PathBuf::from)
        .unwrap_or_else(|_| home_dir().join(".cache"));
    base.join("kodemo")
}

/// Convert an imported `.sql` dump into a sibling SQLite database. The output
/// is `<name>.sqlite`, matching the workflow Adminer expects for SQLite.
pub fn import_sql(path: &Path) -> Result<PathBuf, String> {
    let extension = path
        .extension()
        .and_then(|e| e.to_str())
        .unwrap_or_default()
        .to_ascii_lowercase();
    if extension != "sql" {
        return Err("Choose a .sql file to import.".to_owned());
    }
    let output = path.with_extension("sqlite");
    let _ = fs::remove_file(&output);
    let script = fs::read_to_string(path).map_err(|e| format!("read SQL: {e}"))?;
    // Use the sqlite3 CLI when the system has it, otherwise the bundled PHP
    // runtime's SQLite3 extension, so a .sql import never needs extra packages.
    let (program, args): (PathBuf, Vec<std::ffi::OsString>) = if let Some(sqlite) =
        find_program("sqlite3")
    {
        (sqlite, vec!["-bail".into()])
    } else {
        let stage = AtomicU8::new(STAGE_IDLE);
        let progress = AtomicU32::new(0);
        let php = ensure_php(&stage, &progress)?;
        (
            php,
            vec![
                "-r".into(),
                "$db = new SQLite3($argv[1]); $sql = stream_get_contents(STDIN); if ($sql === false || $sql === '') { fwrite(STDERR, 'empty SQL'); exit(1); } if (!$db->exec($sql)) { fwrite(STDERR, $db->lastErrorMsg()); exit(1); }"
                    .into(),
            ],
        )
    };
    let mut child = Command::new(program)
        .args(&args)
        .arg(&output)
        .stdin(Stdio::piped())
        .stdout(Stdio::null())
        .stderr(Stdio::piped())
        .spawn()
        .map_err(|e| format!("SQLite engine: {e}"))?;
    if let Some(stdin) = child.stdin.as_mut() {
        stdin
            .write_all(script.as_bytes())
            .map_err(|e| format!("SQL import: {e}"))?;
    }
    let output_result = child
        .wait_with_output()
        .map_err(|e| format!("sqlite3: {e}"))?;
    if !output_result.status.success() {
        let _ = fs::remove_file(&output);
        return Err(format!(
            "SQL import failed: {}",
            String::from_utf8_lossy(&output_result.stderr).trim()
        ));
    }
    Ok(output)
}

/// One HTTP round-trip against the local PHP server. Returns the status code
/// when the server answered, which is stronger evidence than a listening port.
fn http_status(port: u16, path: &str) -> Option<u16> {
    let address = SocketAddr::from(([127, 0, 0, 1], port));
    let mut stream = TcpStream::connect_timeout(&address, Duration::from_millis(500)).ok()?;
    let _ = stream.set_read_timeout(Some(Duration::from_millis(900)));
    let request = format!(
        "GET {path} HTTP/1.1\r\nHost: 127.0.0.1:{port}\r\nConnection: close\r\n\r\n"
    );
    stream.write_all(request.as_bytes()).ok()?;
    let mut response = [0u8; 32];
    let read = stream.read(&mut response).ok()?;
    let text = std::str::from_utf8(&response[..read]).ok()?;
    let mut parts = text.split_whitespace();
    if !parts.next()?.starts_with("HTTP/") {
        return None;
    }
    parts.next()?.parse().ok()
}

/// Download `url` into `dest` with curl, reporting byte progress (0..=1000)
/// while it runs. The caller owns the destination and removes partial files.
fn download_to_file(url: &str, dest: &Path, progress: &AtomicU32) -> Result<u64, String> {
    let total = remote_size(url);
    let _ = fs::remove_file(dest);
    let mut child = Command::new("curl")
        .args(["-fL", "--retry", "2", "--connect-timeout", "20", "-o"])
        .arg(dest)
        .arg(url)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()
        .map_err(|e| format!("curl is required to download {url}: {e}"))?;
    loop {
        match child.try_wait() {
            Ok(Some(status)) => {
                if !status.success() {
                    let _ = fs::remove_file(dest);
                    return Err(format!("Download failed ({status})."));
                }
                break;
            }
            Ok(None) => {}
            Err(err) => {
                let _ = fs::remove_file(dest);
                return Err(format!("Download failed: {err}"));
            }
        }
        if let Some(total) = total.filter(|total| *total > 0) {
            let written = fs::metadata(dest).map(|meta| meta.len()).unwrap_or(0);
            let permille = (written.min(total) as f64 / total as f64 * 1000.0).round() as u32;
            progress.store(permille.min(1000), Ordering::Relaxed);
        }
        thread::sleep(Duration::from_millis(120));
    }
    let len = fs::metadata(dest).map(|meta| meta.len()).unwrap_or(0);
    progress.store(1000, Ordering::Relaxed);
    Ok(len)
}


/// Best-effort Content-Length lookup so the progress bar is determinate. Servers
/// that omit it simply leave the bar in its indeterminate state.
fn remote_size(url: &str) -> Option<u64> {
    let output = Command::new("curl")
        .args(["-fsIL", "--connect-timeout", "12", "--max-time", "30", url])
        .output()
        .ok()?;
    if !output.status.success() {
        return None;
    }
    let text = String::from_utf8_lossy(&output.stdout);
    text.lines().rev().find_map(|line| {
        let (key, value) = line.split_once(':')?;
        if key.trim().eq_ignore_ascii_case("content-length") {
            value.trim().parse().ok()
        } else {
            None
        }
    })
}
