//! Optional PHP development server with SQLite support and Adminer.
//!
//! The server is entirely user-local and only binds to 127.0.0.1. Adminer is
//! downloaded once into Kodemo's cache and served through a tiny router, so a
//! project's public document root is never polluted with tooling files.

use crate::settings::home_dir;
use crate::theme::ThemePalette;
use egui::Color32;
use std::fs;
use std::io::{Read, Write};
use std::net::TcpStream;
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::sync::mpsc::{channel, Receiver};
use std::thread;
use std::time::{Duration, Instant};

#[derive(Clone, Debug, PartialEq)]
pub enum PhpStatus {
    Off,
    Starting,
    Running,
    Failed(String),
}

pub struct PhpServer {
    child: Option<Child>,
    rx: Option<Receiver<Result<(Child, u16), String>>>,
    pub status: PhpStatus,
    pub port: u16,
    pub root: Option<PathBuf>,
    pub adminer_path: PathBuf,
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
        }
    }
}

impl PhpServer {
    pub fn is_running(&self) -> bool {
        matches!(self.status, PhpStatus::Running)
    }

    pub fn url(&self) -> String {
        format!("http://127.0.0.1:{}/__kodemo_adminer", self.port)
    }

    pub fn site_url(&self) -> String {
        format!("http://127.0.0.1:{}/", self.port)
    }

    /// Paint Adminer with the current Kodemo palette. Adminer loads an
    /// `adminer.css` beside its entry point; our router serves that file.
    pub fn apply_theme(&self, palette: &ThemePalette) {
        let css = format!(
            ":root{{color-scheme:{scheme}}}\n\
             body,#content,#menu,#breadcrumb,#lang,#footer{{background:{bg} !important;color:{fg} !important;}}\n\
             #menu,#breadcrumb,#lang{{border-color:{border} !important;}}\n\
             a,a:visited{{color:{accent} !important;}}\n\
             input,select,textarea,button{{background:{panel} !important;color:{fg} !important;border:1px solid {border} !important;border-radius:6px !important;}}\n\
             input:focus,select:focus,textarea:focus{{outline:2px solid {accent} !important;outline-offset:1px;}}\n\
             table,td,th{{border-color:{border} !important;}}\n\
             th{{background:{panel_alt} !important;color:{fg} !important;}}\n\
             tr:nth-child(even) td{{background:{panel_alt} !important;}}\n\
             .error,.error a{{color:{error} !important;}}\n\
             #menu a.active{{background:{accent} !important;color:{accent_fg} !important;}}\n",
            scheme = if palette.dark { "dark" } else { "light" },
            bg = css_color(palette.editor),
            fg = css_color(palette.fg),
            border = css_color(palette.border),
            accent = css_color(palette.accent),
            accent_fg = css_color(palette.accent_fg),
            panel = css_color(palette.panel),
            panel_alt = css_color(palette.panel_alt),
            error = css_color(palette.error),
        );
        let _ = fs::create_dir_all(cache_dir());
        let _ = fs::write(cache_dir().join("adminer.css"), css);
    }

    pub fn start(&mut self, root: PathBuf, port: u16) {
        if matches!(self.status, PhpStatus::Starting) {
            return;
        }
        self.stop();
        self.root = Some(root.clone());
        self.port = port;
        self.status = PhpStatus::Starting;
        let adminer = self.adminer_path.clone();
        let (tx, rx) = channel();
        self.rx = Some(rx);
        let _ = thread::Builder::new()
            .name("kodemo-php-server".to_owned())
            .spawn(move || {
                let result = spawn_server(&root, port, &adminer);
                let _ = tx.send(result);
            });
    }

    pub fn poll(&mut self) -> bool {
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

fn spawn_server(root: &Path, preferred_port: u16, adminer: &Path) -> Result<(Child, u16), String> {
    if !root.is_dir() {
        return Err("Open a workspace before starting the PHP server.".to_owned());
    }
    let php = ensure_php()?;
    ensure_adminer(adminer)?;
    let router = cache_dir().join("php-router.php");
    let adminer_css = cache_dir().join("adminer.css");
    // Adminer only auto-loads an `adminer.css` from its working directory, so
    // it is included with a scoped chdir. Its resulting link is relative to the
    // entry point and is served by the `/adminer.css` branch below.
    let router_source = format!(
        "<?php\n$uri = parse_url($_SERVER['REQUEST_URI'], PHP_URL_PATH);\n\
         if ($uri === '/__kodemo_adminer' || $uri === '/__kodemo_adminer/') {{\n\
         $cwd = getcwd();\n\
         chdir(dirname({:?}));\n\
         require {:?};\n\
         chdir($cwd);\n\
         return true;\n\
         }}\n\
         if ($uri === '/adminer.css') {{ header('Content-Type: text/css'); readfile({:?}); return true; }}\n\
         return false;\n",
        adminer, adminer, adminer_css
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
                // PHP prints "Development Server started" almost immediately.
                let start = Instant::now();
                while start.elapsed() < Duration::from_secs(4) {
                    if TcpStream::connect(("127.0.0.1", port)).is_ok() {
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
                return Err("PHP did not start within 4 seconds.".to_owned());
            }
            Err(err) => return Err(format!("Could not start PHP: {err}")),
        }
    }
    Err(format!("Could not find a free PHP port: {last_error}"))
}

fn css_color(color: Color32) -> String {
    format!("#{:02x}{:02x}{:02x}", color.r(), color.g(), color.b())
}

fn ensure_adminer(path: &Path) -> Result<(), String> {
    if fs::metadata(path).map(|m| m.len()).unwrap_or(0) > 200_000 {
        return Ok(());
    }
    fs::create_dir_all(cache_dir()).map_err(|e| format!("Adminer cache: {e}"))?;
    let partial = path.with_extension("php.part");
    let urls = [
        "https://www.adminer.org/latest.php",
        "https://github.com/vrana/adminer/releases/latest/download/adminer-4.17.1.php",
    ];
    let mut last = String::new();
    for url in urls {
        let status = Command::new("curl")
            .args(["-fL", "--retry", "2", "--connect-timeout", "15", "-o"])
            .arg(&partial)
            .arg(url)
            .status();
        match status {
            Ok(status) if status.success() => {
                if fs::metadata(&partial).map(|m| m.len()).unwrap_or(0) > 200_000 {
                    fs::rename(&partial, path).map_err(|e| format!("Adminer install: {e}"))?;
                    return Ok(());
                }
            }
            Ok(status) => last = format!("Adminer download failed ({status})."),
            Err(err) => last = format!("curl is required to download Adminer: {err}"),
        }
        let _ = fs::remove_file(&partial);
    }
    Err(last)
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
fn ensure_php() -> Result<PathBuf, String> {
    if let Some(php) = find_program("php") {
        return Ok(php);
    }
    let bundled = bundled_php();
    if php_runs(&bundled) {
        return Ok(bundled);
    }
    install_php_runtime()?;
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
fn install_php_runtime() -> Result<(), String> {
    let dir = cache_dir().join("php");
    fs::create_dir_all(&dir).map_err(|e| format!("PHP runtime folder: {e}"))?;
    let archive = dir.join("php.tar.gz");
    let partial = dir.join("php.tar.gz.part");
    let mut last_error = String::new();
    for url in php_download_urls() {
        let status = Command::new("curl")
            .args([
                "-fL",
                "--retry",
                "2",
                "--connect-timeout",
                "20",
                "-o",
            ])
            .arg(&partial)
            .arg(&url)
            .status();
        match status {
            Ok(status) if status.success() => {
                if fs::metadata(&partial).map(|m| m.len()).unwrap_or(0) < 15_000_000 {
                    let _ = fs::remove_file(&partial);
                    last_error = "The PHP runtime download was incomplete.".to_owned();
                    continue;
                }
                fs::rename(&partial, &archive)
                    .map_err(|e| format!("PHP runtime download: {e}"))?;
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
            Ok(status) => {
                let _ = fs::remove_file(&partial);
                last_error = format!("PHP runtime download failed ({status}).");
            }
            Err(err) => {
                let _ = fs::remove_file(&partial);
                last_error = format!("curl is required to download PHP: {err}");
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
        let php = ensure_php()?;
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

#[allow(dead_code)]
fn health(port: u16) -> bool {
    let Ok(mut stream) = TcpStream::connect(("127.0.0.1", port)) else {
        return false;
    };
    let request = format!(
        "GET /__kodemo_adminer HTTP/1.1\r\nHost: 127.0.0.1:{port}\r\nConnection: close\r\n\r\n"
    );
    if stream.write_all(request.as_bytes()).is_err() {
        return false;
    }
    let mut response = [0u8; 64];
    stream.read(&mut response).is_ok()
        && (response.starts_with(b"HTTP/1.1 200") || response.starts_with(b"HTTP/1.0 200"))
}
