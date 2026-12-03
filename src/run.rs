//! Project-aware Run tasks.
//!
//! Pressing Run saves the open documents, then either starts the built-in live
//! preview (for static HTML/CSS) or sends the compile/run command for the
//! active project straight to the integrated terminal. Detection prefers
//! project manifests (`Cargo.toml`, `package.json`, `go.mod`, …) so the command
//! matches the project rather than just the file in focus.

use crate::syntax::Language;
use serde_json::Value;
use std::fs;
use std::path::{Path, PathBuf};

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum RunAction {
    /// Static web content: show the embedded preview instead of a shell task.
    Preview,
    /// Shell command executed with the project root as the working directory.
    Command(String),
}

/// Executables Kodemo may need, paired with the Debian/Ubuntu package that
/// provides them. Shared by the run-time preflight check and the parser that
/// watches terminal errors, so both always offer the same install command.
pub const TOOLS: &[(&str, &str)] = &[
    ("rustc", "rustc"),
    ("cargo", "cargo"),
    ("gcc", "gcc"),
    ("g++", "g++"),
    ("cc", "gcc"),
    ("c++", "g++"),
    ("clang", "clang"),
    ("node", "nodejs"),
    ("npm", "npm"),
    ("npx", "npm"),
    ("tsx", "node-tsx"),
    ("tsc", "node-typescript"),
    ("python", "python3"),
    ("python3", "python3"),
    ("javac", "default-jdk"),
    ("java", "default-jre"),
    ("go", "golang-go"),
    ("php", "php-cli"),
    ("lua", "lua5.4"),
    ("lua5.4", "lua5.4"),
    ("luac", "lua5.4"),
    ("ruby", "ruby"),
    ("perl", "perl"),
    ("rscript", "r-base-core"),
    ("julia", "julia"),
    ("dart", "dart"),
    ("swift", "swiftlang"),
    ("kotlin", "kotlin"),
    ("kotlinc", "kotlin"),
    ("scala", "scala"),
    ("scalac", "scala"),
    ("dotnet", "dotnet-sdk-8.0"),
    ("ghc", "ghc"),
    ("runghc", "runghc"),
    ("zig", "zig"),
    ("nim", "nim"),
    ("pwsh", "powershell"),
    ("nasm", "nasm"),
    ("ld", "binutils"),
    ("elixir", "elixir"),
    ("groovy", "groovy"),
    ("solc", "solc"),
    ("make", "make"),
    ("cmake", "cmake"),
    ("git", "git"),
    ("ffmpeg", "ffmpeg"),
];

/// Programs a shell command needs that are not available on PATH.
///
/// `Run` and `Compile` call this before spawning anything, so a missing
/// interpreter is reported immediately instead of depending on how the user's
/// shell (bash, zsh, fish, dash) words its `command not found` error.
pub fn missing_for_command(command: &str) -> Vec<(String, String)> {
    let mut missing: Vec<(String, String)> = Vec::new();
    for token in command.split(|ch: char| {
        ch.is_whitespace() || matches!(ch, '&' | '|' | ';' | '(' | ')' | '<' | '>')
    }) {
        let token = token.trim_matches(|ch| ch == '\'' || ch == '"' || ch == '`');
        if token.is_empty() {
            continue;
        }
        let name = Path::new(token)
            .file_name()
            .and_then(|name| name.to_str())
            .unwrap_or(token)
            .to_ascii_lowercase();
        let Some(package) = package_for(&name) else {
            continue;
        };
        if missing.iter().any(|(tool, _)| tool == &name) {
            continue;
        }
        let available = if token.contains('/') {
            is_executable(Path::new(token))
        } else {
            on_path(token)
        };
        if !available {
            missing.push((name, package.to_owned()));
        }
    }
    missing
}

pub fn package_for(tool: &str) -> Option<&'static str> {
    TOOLS
        .iter()
        .find(|(name, _)| *name == tool)
        .map(|(_, package)| *package)
}

fn is_executable(path: &Path) -> bool {
    let Ok(metadata) = fs::metadata(path) else {
        return false;
    };
    if !metadata.is_file() {
        return false;
    }
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        metadata.permissions().mode() & 0o111 != 0
    }
    #[cfg(not(unix))]
    {
        true
    }
}

fn on_path(program: &str) -> bool {
    std::env::var_os("PATH")
        .map(|paths| std::env::split_paths(&paths).any(|dir| is_executable(&dir.join(program))))
        .unwrap_or(false)
}

/// Recognise a missing executable in a shell error line, across the wordings
/// used by bash, dash, zsh and fish (`python3: command not found`,
/// `command not found: python3`, `Unknown command: python3`, …).
pub fn missing_tool_in_line(line: &str) -> Option<(&'static str, &'static str)> {
    let lower = line.to_ascii_lowercase();
    // Extract only the program named by the shell's missing-command message.
    // Scanning every token would turn an interpreter's own "can't open file …
    // No such file or directory" error into a bogus install prompt.
    let candidate = program_after(&lower, "command not found:")
        .or_else(|| program_after(&lower, "unknown command"))
        .or_else(|| program_before(&lower, ": command not found"))
        .or_else(|| program_before(&lower, ": not found"))
        .or_else(|| program_before(&lower, ": no such file or directory"))
        .or_else(|| program_before(&lower, " is not installed"))
        .or_else(|| program_before(&lower, " not found"))?;
    let candidate = candidate.rsplit('/').next().unwrap_or(candidate);
    TOOLS
        .iter()
        .copied()
        .find(|(tool, _)| tool.eq_ignore_ascii_case(candidate))
}

/// First whole token after `marker`, ignoring quotes, colons and whitespace.
fn program_after<'a>(line: &'a str, marker: &str) -> Option<&'a str> {
    let index = line.find(marker)? + marker.len();
    split_programs(&line[index..]).next()
}

/// Last whole token before `marker`.
fn program_before<'a>(line: &'a str, marker: &str) -> Option<&'a str> {
    let index = line.rfind(marker)?;
    split_programs(&line[..index]).last()
}

fn split_programs(text: &str) -> impl Iterator<Item = &str> {
    text.split(|ch: char| {
        ch.is_whitespace()
            || matches!(
                ch,
                ':' | '\'' | '"' | '`' | '(' | ')' | ';' | ',' | '[' | ']'
            )
    })
    .filter(|token| !token.is_empty())
}

pub fn plan(root: &Path, active: Option<&Path>) -> Option<RunAction> {
    let language = active.map(Language::from_path);
    let active = active.filter(|path| path.starts_with(root));
    let file = active.and_then(|path| path.strip_prefix(root).ok());

    // Static pages are better served by Kodemo's live-reload preview than by a
    // shell command. Plain CSS files use the project's index.html.
    if matches!(language, Some(Language::Html | Language::Css)) && has_static_index(root) {
        return Some(RunAction::Preview);
    }

    if let Some(script) = node_script(root) {
        return Some(RunAction::Command(script));
    }
    if root.join("Cargo.toml").is_file() {
        return Some(RunAction::Command("cargo run".to_owned()));
    }
    if root.join("go.mod").is_file() {
        return Some(RunAction::Command("go run .".to_owned()));
    }
    if root.join("manage.py").is_file() {
        return Some(RunAction::Command("python3 manage.py runserver".to_owned()));
    }
    if let Some(entry) = python_entry(root) {
        return Some(RunAction::Command(format!(
            "python3 -u {}",
            quote(&entry)
        )));
    }
    if root.join("pom.xml").is_file() {
        return Some(RunAction::Command(
            "mvn -q compile exec:java".to_owned(),
        ));
    }
    if root.join("build.gradle").is_file() || root.join("build.gradle.kts").is_file() {
        return Some(RunAction::Command("./gradlew run".to_owned()));
    }
    if root.join("composer.json").is_file() {
        if let Some(entry) = first_existing(root, &["public/index.php", "index.php"]) {
            return Some(RunAction::Command(format!(
                "php -S 127.0.0.1:8000 -t {}",
                quote(entry.parent().unwrap_or(root))
            )));
        }
    }
    if root.join("Makefile").is_file() {
        return Some(RunAction::Command("make".to_owned()));
    }

    if matches!(language, Some(Language::Html | Language::Css)) {
        return Some(RunAction::Preview);
    }

    let file = file?;
    let language = language?;
    let relative = quote(file);
    let command = match language {
        Language::Rust => {
            let output = std::env::temp_dir().join(format!("kodemo-run-{}", std::process::id()));
            format!(
                "rustc {} -O -o {} && {}",
                relative,
                quote(&output),
                quote(&output)
            )
        }
        Language::Python => format!("python3 -u {relative}"),
        Language::JavaScript => format!("node {relative}"),
        Language::TypeScript => {
            let local = root.join("node_modules/.bin/tsx");
            if local.is_file() {
                format!("./node_modules/.bin/tsx {relative}")
            } else {
                format!("node --experimental-strip-types {relative}")
            }
        }
        Language::C => {
            let output = std::env::temp_dir().join(format!("kodemo-run-{}", std::process::id()));
            format!(
                "cc {} -O2 -o {} -lm && {}",
                relative,
                quote(&output),
                quote(&output)
            )
        }
        Language::Cpp => {
            let output = std::env::temp_dir().join(format!("kodemo-run-{}", std::process::id()));
            format!(
                "c++ {} -O2 -o {} -lm && {}",
                relative,
                quote(&output),
                quote(&output)
            )
        }
        Language::Php => format!("php {relative}"),
        Language::Java => {
            let class = file
                .file_stem()
                .and_then(|name| name.to_str())
                .unwrap_or("Main")
                .to_owned();
            let class_dir = file
                .parent()
                .filter(|parent| !parent.as_os_str().is_empty())
                .unwrap_or(Path::new("."));
            format!(
                "javac {} && java -cp {} {class}",
                relative,
                quote(class_dir)
            )
        }
        Language::Go => format!("go run {relative}"),
        Language::CSharp => format!("dotnet run {relative}"),
        Language::Kotlin => format!("kotlin {relative}"),
        Language::Lua => format!("lua {relative}"),
        Language::Swift => format!("swift {relative}"),
        Language::Ruby => format!("ruby {relative}"),
        Language::Dart => format!("dart run {relative}"),
        Language::Scala => format!("scala {relative}"),
        Language::R => format!("Rscript {relative}"),
        Language::Perl => format!("perl {relative}"),
        Language::Elixir => format!("elixir {relative}"),
        Language::Haskell => format!("runghc {relative}"),
        Language::Zig => format!("zig run {relative}"),
        Language::Nim => format!("nim r {relative}"),
        Language::Julia => format!("julia {relative}"),
        Language::PowerShell => format!("pwsh -File {relative}"),
        Language::Assembly => {
            let output = std::env::temp_dir().join(format!("kodemo-run-{}", std::process::id()));
            format!(
                "nasm -f elf64 {} -o {}.o && ld {}.o -o {} && {}",
                relative,
                quote(&output),
                quote(&output),
                quote(&output),
                quote(&output)
            )
        }
        Language::Groovy => format!("groovy {relative}"),
        Language::ObjectiveC => format!("clang {relative} -o /tmp/kodemo-objc-run -lobjc && /tmp/kodemo-objc-run"),
        Language::Shell => format!("bash {relative}"),
        Language::Sql
        | Language::Solidity
        | Language::Json
        | Language::Markdown
        | Language::Toml
        | Language::Yaml
        | Language::Plain => return None,
        Language::Html | Language::Css => return Some(RunAction::Preview),
    };
    Some(RunAction::Command(command))
}

/// Compile/syntax-check the active file without running it.
/// Python is interpreted at runtime, so its compile task uses `py_compile`.
pub fn compile_plan(root: &Path, active: Option<&Path>) -> Option<String> {
    let active = active?;
    let language = Language::from_path(active);
    let file = active.strip_prefix(root).ok()?;
    if file.as_os_str().is_empty() {
        return None;
    }
    let relative = quote(file);
    Some(match language {
        Language::Rust => {
            if root.join("Cargo.toml").is_file() {
                "cargo check".to_owned()
            } else {
                let out = std::env::temp_dir()
                    .join(format!("kodemo-check-{}.rmeta", std::process::id()));
                format!(
                    "rustc --edition 2021 --emit=metadata -o {} {}",
                    quote(&out),
                    relative
                )
            }
        }
        Language::Python => format!("python3 -m py_compile {relative}"),
        Language::JavaScript => format!("node --check {relative}"),
        Language::TypeScript => {
            if root.join("tsconfig.json").is_file() {
                "npx --no-install tsc --noEmit".to_owned()
            } else {
                format!("npx --no-install tsc --noEmit {relative}")
            }
        }
        Language::C => format!("cc -fsyntax-only {relative}"),
        Language::Cpp => format!("c++ -fsyntax-only {relative}"),
        Language::Php => format!("php -l {relative}"),
        Language::Java => {
            let output = std::env::temp_dir()
                .join(format!("kodemo-java-{}", std::process::id()));
            format!(
                "mkdir -p {} && javac -d {} {}",
                quote(&output),
                quote(&output),
                relative
            )
        }
        Language::Go => {
            if root.join("go.mod").is_file() {
                "go build ./...".to_owned()
            } else {
                let out = std::env::temp_dir()
                    .join(format!("kodemo-check-{}", std::process::id()));
                format!("go build -o {} {}", quote(&out), relative)
            }
        }
        Language::Shell => format!("bash -n {relative}"),
        Language::CSharp => {
            let project = fs::read_dir(root).ok().is_some_and(|entries| {
                entries.flatten().any(|entry| {
                    entry
                        .path()
                        .extension()
                        .is_some_and(|ext| ext == "csproj")
                })
            });
            if project {
                "dotnet build -c Release".to_owned()
            } else {
                format!("csc -nologo -target:library {relative}")
            }
        }
        Language::Kotlin => {
            let out = std::env::temp_dir().join(format!("kodemo-kt-{}", std::process::id()));
            format!("kotlinc {} -d {}", relative, quote(&out))
        }
        Language::Lua => format!("luac -p {relative}"),
        Language::Swift => format!("swiftc -typecheck {relative}"),
        Language::Ruby => format!("ruby -c {relative}"),
        Language::Dart => format!("dart analyze {relative}"),
        Language::Scala => format!("scalac {relative}"),
        Language::Perl => format!("perl -c {relative}"),
        Language::Haskell => format!("ghc -fno-code {relative}"),
        Language::Zig => format!("zig ast-check {relative}"),
        Language::Nim => format!("nim check {relative}"),
        Language::Assembly => format!("nasm -f elf64 {relative} -o /tmp/kodemo-asm.o"),
        Language::Solidity => format!("solc --bin {relative}"),
        Language::ObjectiveC => format!("clang -fsyntax-only {relative}"),
        Language::Groovy => format!("groovyc -d /tmp {relative}"),
        Language::Html
        | Language::Css
        | Language::Sql
        | Language::Json
        | Language::Markdown
        | Language::Toml
        | Language::Yaml
        | Language::R
        | Language::Elixir
        | Language::Julia
        | Language::PowerShell
        | Language::Plain => return None,
    })
}

fn has_static_index(root: &Path) -> bool {
    root.join("index.html").is_file() || root.join("index.htm").is_file()
}

fn python_entry(root: &Path) -> Option<String> {
    first_existing(root, &["main.py", "app.py", "run.py", "server.py"])
        .map(|path| path.to_string_lossy().to_string())
}

fn first_existing(root: &Path, names: &[&str]) -> Option<PathBuf> {
    names
        .iter()
        .map(|name| root.join(name))
        .find(|path| path.is_file())
}

fn node_script(root: &Path) -> Option<String> {
    let raw = fs::read_to_string(root.join("package.json")).ok()?;
    let value: Value = serde_json::from_str(&raw).ok()?;
    let scripts = value.get("scripts")?;
    for (key, command) in [("start", "npm start"), ("dev", "npm run dev")] {
        if scripts.get(key).and_then(Value::as_str).is_some() {
            return Some(command.to_owned());
        }
    }
    None
}

/// POSIX shell single-quote so paths with spaces or apostrophes stay safe.
fn quote(path: impl AsRef<Path>) -> String {
    let text = path.as_ref().to_string_lossy();
    let escaped = text.replace('\'', "'\\''");
    format!("'{escaped}'")
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;

    fn fixture(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!(
            "kodemo-run-test-{}-{name}",
            std::process::id()
        ));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        dir
    }

    #[test]
    fn cargo_project_runs_cargo() {
        let dir = fixture("cargo");
        fs::write(dir.join("Cargo.toml"), "[package]").unwrap();
        assert_eq!(
            plan(&dir, Some(&dir.join("src/main.rs"))),
            Some(RunAction::Command("cargo run".to_owned()))
        );
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn active_python_file_runs_with_python3() {
        let dir = fixture("python");
        let file = dir.join("hello world.py");
        fs::write(&file, "print('hi')").unwrap();
        assert_eq!(
            plan(&dir, Some(&file)),
            Some(RunAction::Command(
                "python3 -u 'hello world.py'".to_owned()
            ))
        );
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn static_html_uses_preview() {
        let dir = fixture("web");
        fs::write(dir.join("index.html"), "<html></html>").unwrap();
        assert_eq!(
            plan(&dir, Some(&dir.join("index.html"))),
            Some(RunAction::Preview)
        );
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn node_start_script_wins_over_file() {
        let dir = fixture("node");
        fs::write(
            dir.join("package.json"),
            r#"{"scripts":{"start":"vite"}}"#,
        )
        .unwrap();
        assert_eq!(
            plan(&dir, Some(&dir.join("app.js"))),
            Some(RunAction::Command("npm start".to_owned()))
        );
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn python_compile_uses_py_compile() {
        let dir = fixture("python-compile");
        let file = dir.join("main.py");
        fs::write(&file, "print('hi')").unwrap();
        assert_eq!(
            compile_plan(&dir, Some(&file)),
            Some("python3 -m py_compile 'main.py'".to_owned())
        );
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn html_has_no_compile_step() {
        let dir = fixture("web-compile");
        let file = dir.join("index.html");
        fs::write(&file, "<html></html>").unwrap();
        assert_eq!(compile_plan(&dir, Some(&file)), None);
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn detects_missing_tools_across_shell_wordings() {
        assert_eq!(
            missing_tool_in_line("bash: line 1: python3: command not found"),
            Some(("python3", "python3"))
        );
        assert_eq!(
            missing_tool_in_line("zsh:1: command not found: python3"),
            Some(("python3", "python3"))
        );
        assert_eq!(
            missing_tool_in_line("fish: Unknown command: lua"),
            Some(("lua", "lua5.4"))
        );
        assert_eq!(
            missing_tool_in_line("sh: 1: node: not found"),
            Some(("node", "nodejs"))
        );
        assert_eq!(missing_tool_in_line("build finished successfully"), None);
        // An interpreter's own file error is not a missing interpreter.
        assert_eq!(
            missing_tool_in_line(
                "python3: can't open file '/tmp/x.py': [Errno 2] No such file or directory"
            ),
            None
        );
    }

    #[test]
    fn preflight_only_flags_known_programs() {
        assert!(missing_for_command("ls -la").is_empty());
        assert!(missing_for_command("kodemo-not-a-tool --flag").is_empty());
    }

    #[test]
    fn quotes_are_escaped() {
        assert_eq!(quote(Path::new("it's here.rs")), "'it'\\''s here.rs'");
    }
}
