<div align="center">

<img src="assets/banner.png" alt="Kodemo's banner with icon and Kodemi mascot" width="75%" />

---

**A native code editor that respects your machine.**

Written in 100% Rust · Built with egui · No Electron · No telemetry

[![License](https://img.shields.io/badge/license-MIT%20OR%20Apache--2.0-blue.svg)](#license)
[![Platform](https://img.shields.io/badge/platform-linux%20%7C%20windows%20%7C%20macos-lightgrey.svg)](#installation)

[Features](#features) · [Requirements](#requirements) · [Installation](#installation) · [Building](#building-from-source) · [Packaging](#packaging-a-deb) · [Configuration](#configuration)

</div>

---

## Why Kodemo?

Most modern editors are built on Electron and quietly send usage data to a server. Kodemo is not.

- **Native Rust binary.** One executable, no runtime, no Node.js.
- **Lean on RAM.** Around 90 MB idle on Linux, and heavy features unload when idle.
- **Zero telemetry.** Kodemo sends nothing to any server. Audit it yourself — it's open source.
- **Runs on old hardware.** From OpenGL 2.0 GPUs to modern ones, with software fallback.
- **Cross-platform.** Linux, Windows and macOS — same editor everywhere.

---

## Features

### 🖥️ Native and cross-platform

Linux (`.deb`, AppImage), Windows (`.exe`), macOS (`.dmg`). Runs on OpenGL 2.0 hardware with automatic software-rendering fallback.

### 📝 Editor

VS Code–style layout, syntax highlighting, line numbers, font ligatures, command palette, file tree, right-click **Select All**, word wrap on by default, automatic HTML/bracket/quote closing, diacritics input, and a color popup that appears while you type `#hex`, `rgb(...)` or a CSS color name. New files stay as unsaved buffers until **Ctrl+S**. Ctrl+= and Ctrl+- zoom only the editor text; the rest of the UI stays put. Scroll over the tab strip to switch files.

### 🌍 Languages

Rust, Python, JavaScript, TypeScript, HTML, CSS, JSON, Markdown, TOML, YAML, Shell, SQL, C, C++, C#, Java, Go, PHP, Kotlin, Lua, Swift, Ruby, Dart, Scala, R, Perl, Elixir, Haskell, Zig, Nim, Julia, PowerShell, Assembly, Solidity, Objective-C and Groovy. Local word suggestions include language keywords, standard-library names, identifiers from the open file, and ready-to-run compile/test commands on an empty line.

### 🤖 Local AI ghost autocomplete

**Qwen 2.5 Coder 0.5B (code-only, Q4_0)** running locally via `llama.cpp`. No cloud, no API key, no network after the one-time model download. FIM prompting, context-aware multi-line suggestions, prompt caching, and a CPU priority boost for the local server. The sidebar shows the active GGUF and can switch between installed models.

Ghost text fades in token by token in an opaque, bordered block, so it never sits transparently on top of the surrounding source. It retries with a wider prompt when Qwen is slow and stops after repeated failures instead of looping. The **AI sidebar** is a responsive chat assistant with the optional Qwen Coder **Instruct** model; it works without an open file. It can propose create/modify/delete actions inside the active workspace, shows a reviewable plan, and only writes files after **Apply changes**. Full project generation happens in a fresh sandbox folder chosen by the model, which then becomes the workspace, so it cannot overwrite user files. Run → **Debug with AI** reviews the current file and lists suspected problems under **Problems**, with red underlines on the named lines. If no model is installed, enabling ghost text downloads Q4_0 or Q4_K_M automatically through Hugging Face, hf-mirror or ModelScope, choosing the fastest reachable mirror. The installer can fetch the code model, the optional chat model, or both.

### 🌐 Built-in WebView

Embedded WebKitGTK panel for live-previewing HTML, CSS, and JS. Serves your workspace on a local port. The mouse wheel is forwarded to the WebKit X11 child, hardware rendering lets WebKit use its GPU compositor, software mode disables DMABUF/compositing, and the helper **suspends when hidden**. The panel slides in and out, and does not open at startup when no workspace exists.

### 🎨 Themes

17 built-in themes, custom theme JSON import, custom TTF/OTF font import, full light/dark support, an AMOLED black mode, and an optional Kodemo-drawn title bar with responsive window controls.

### 🌍 Internationalization

**English** and **Brazilian Portuguese** out of the box, with instant switching. Accented Latin characters and emoji are supported in the editor. The setup wizard follows the machine's `LANG` when choosing its initial language, and new HTML files use the system locale for `<html lang="…">`.

### 🖼️ Hover previews

Hover an image, SVG, video or audio file in the explorer, file picker or an editor path. Images and SVGs render at their original aspect ratio with the **original pixel size** in the caption; MP4/MKV/WebM/AVI/MOV and other videos play live frames inside the hover card (looping through ffmpeg) with a short sound sample through mpv or ffplay. Long names wrap onto their own row so size and resolution never overlap. Audio uses a low-latency buffer, and video hover sound can be disabled in Settings.

### 🛠️ Terminal and diagnostics

Run a terminal command directly from the editor's right-click menu (selection or file path is inserted into the command line). Compiler output is parsed into **Problems**, with the error/warning count in the status bar; click a problem to jump to its file and line. If a build fails because a compiler is missing, Kodemo offers to install the matching apt package through `pkexec`, with the install streamed in the terminal. Errors and crashes have optional sound cues.

### 🎨 Appearance and setup

17 built-in themes, custom palettes, custom theme JSON and TTF import, three bundled UI font families (Inter, System Mono, Space Grotesk), an AMOLED black mode, and an optional built-in title bar. First-run setup is a three-step, responsive graphical wizard with live previews, or a text wizard (`kodemo --setup --tui`). The bundled Welcome project opens only on the first launch after installation; later launches reopen your last folder or start with a calm empty workspace (sidebar and WebView stay closed until a folder is opened). Settings can clear the cache or reinstall Kodemo from scratch.

### 🔔 Updates and recovery

Kodemo checks GitHub releases at startup and shows Kodemi the detective when a newer version or a missing local component is found. Unexpected crashes open a window with Kodemi and the error log in red instead of disappearing silently.

### ⚡ Auto-scaffold

Create an empty file and Kodemo fills in idiomatic boilerplate. One undo removes it. Multi-file scaffolds via `!axum`, `!react`, `!fastapi`.

### 🧩 Snippets

Emmet-compatible (`!`, `html:5`) plus **Bootstrap 5** scaffolding: `bs5`, `bs5:navbar`, `bs5:card`, `bs5:form` and `bs5:modal`. The trigger is included in each suggestion, and the popup shows the short trigger name instead of the full snippet body, so accepting `bs5` inserts the complete starter page. File-name and path completion uses the workspace file list, and ghost suggestions don't hijack Enter — it always inserts a line break.

### 🔋 Energy Saver

Battery-aware profile that throttles CPU, suspends the WebView, and disables ghost text on low power. Fully configurable.

---

## Requirements

Kodemo targets machines that other IDEs have left behind.

### Minimum

| | |
| :--- | :--- |
| CPU | 64-bit dual-core, 1.6 GHz (x86-64 or ARM64) |
| RAM | **1 GB** (2 GB recommended for the local AI) |
| Disk | 40 MB without AI · **~450 MB** with the Q4_0 model · ~550 MB with Q4_K_M |
| GPU | OpenGL 2.0, or Mesa's software renderer |
| Display | 1024 × 600 |
| OS | Linux (X11; Wayland through XWayland), Windows 10, macOS 11 |
| Libraries | `libgl1`, `libx11-6`, `libxkbcommon0`, `libfontconfig1`, `libwebkit2gtk-4.1-0`, `curl`, `yad` |
| Optional | `git` for the Git panel, `ffmpeg`/`ffprobe` for SVG and video hover previews, `mpv`/`ffplay` for video hover sound, `pw-play`/`paplay`/`aplay` for low-latency UI cues |

### Recommended

| | |
| :--- | :--- |
| CPU | Quad-core 2.0 GHz or better |
| RAM | 4 GB |
| Disk | 1 GB free for the editor, model and projects |
| GPU | Any OpenGL 3.3-capable GPU |
| OS | Debian 12 / Ubuntu 22.04 or newer, Windows 11, macOS 13+ |

A 2-core / 1.5 GB machine (tested on a POSITIVO Intel Celeron B800 laptop) runs the editor and the 0.5B model comfortably even with WebKit preview open. Keeping a Electron-class browser open at the same time is what makes a small machine swap.

---

## Installation

### Debian / Ubuntu

Download the `.deb` for your architecture (`amd64` or `arm64`) and install it:

```sh
sudo apt install ./kodemo_0.1.0_amd64.deb
```

The installer asks, through debconf:

1. which **color theme** to start with;
2. whether to use **hardware (OpenGL) or software rendering**;
3. whether to enable the **WebKitGTK website preview** (`libwebkit2gtk-4.1-0` is a package dependency and is reused when already present);
4. which **UI font** to use;
5. whether to install the bundled **llama.cpp `llama-server`** and the local **Qwen Coder Q4_0** model now;
6. whether to also install the optional **Instruct** model for the chat sidebar.

After installation, the same choices are available in the three-step graphical wizard (appearance with live font/theme preview, local AI with resource warnings, then installs with progress). It opens automatically on first launch:

```sh
kodemo --setup        # GUI wizard
kodemo --setup --tui  # text wizard
kodemo --no-setup     # skip the first-run check
```

The final screen is centered and responsive; **Open Kodemo** launches the IDE directly. The post-install step also uses `yad` (or Zenity) to show **“Your setup is done!”** with Kodemi jumping (`kodemi-jump.png`).

Skip a model during setup and Kodemo will offer to download it the first time you enable ghost suggestions; the Instruct model can be added later from **Settings → Local AI**.

### Other platforms

Prebuilt Windows and macOS binaries are on the roadmap. For now, build from source.

---

## Building from source

### 1. Install the toolchain

Rust **1.85 or newer**:

```sh
curl --proto '=https' --tlsv1.2 -sSf https://sh.rustup.rs | sh
# or: sudo apt install cargo rustc
```

Linux build dependencies:

```sh
sudo apt install build-essential pkg-config libgl1-mesa-dev libx11-dev \
    libxkbcommon-dev libfontconfig1-dev libwebkit2gtk-4.1-dev \
    curl yad
```

The WebKitGTK, `curl` and `yad` runtime pieces are required for the embedded preview, mirror downloads and native setup dialogs. `ffmpeg`, `mpv` and `git` are optional preview/audio/source-control helpers.

### 2. Build

```sh
git clone https://github.com/miguel04685/kodemo.git
cd kodemo
cargo build --release --offline --bins
```

The `--offline` flag is supported and recommended for reproducible builds; delete it if you need Cargo to fetch crates for the first time.

Binaries land in `target/release/`:

- `kodemo` — the editor;
- `kodemo-webview` — the WebKit helper (optional at runtime).

Run it:

```sh
./target/release/kodemo
./target/release/kodemo ~/projects/my-app
```

If the GPU driver refuses to create a context, Kodemo relaunches itself with Mesa's software rasterizer. Force it with:

```sh
kodemo --software
```

For a complete option list, including model download commands and the setup wizards:

```sh
kodemo --help
```

### 3. Test

```sh
cargo test --offline
```

---

## Packaging a .deb

```sh
./packaging/build-deb.sh
```

This builds both binaries, stages the desktop file, icons, the jumping Kodemi image and — when available — the bundled `llama.cpp` runtime, then writes:

```
target/kodemo_0.1.0_amd64.deb
```

Cross-building is intentionally refused: the package embeds native shared libraries, so build the ARM64 package on an ARM64 machine (or in an ARM64 container). The same script then produces `kodemo_0.1.0_arm64.deb`.

Package contents, installation size and dependency prompts live in `packaging/debian/` (`control.in`, `postinst`, `templates`).

---

## Configuration

Settings live in `~/.config/kodemo/settings.json` (or `$XDG_CONFIG_HOME/kodemo/settings.json`) and can be edited by hand or through **File → Settings**.

Useful environment variables:

| Variable | Effect |
| :--- | :--- |
| `KODEMO_CONFIG_DIR` | Use a different settings folder (portable installs, tests) |
| `KODEMO_WEBVIEW_HELPER` | Point at a specific `kodemo-webview` binary |
| `KODEMO_SOFTWARE_CHILD` | Internal flag used by the software-rendering relaunch |
| `LIBGL_ALWAYS_SOFTWARE=1` | Force Mesa's software renderer |

Model files are discovered in `~/.local/share/kodemo/models/`; `llama-server` in `~/.local/share/kodemo/llama/`, `~/.local/bin/`, `/usr/lib/kodemo/llama/` or `PATH`.

---

## Performance

Kodemo releases resources when they aren't in use:

| State | Approximate memory |
| :--- | :--- |
| Idle, start page, AI off, no WebView | **~65 MB** (77 MB with the first-run missing-dependency popup) |
| Project open, AI off, WebView closed | **~100 MB** |
| + Local AI loaded | **~400 MB** |
| + WebView showing a real website | **~700 MB** |
| **After AI unload + WebView suspend** | **~120 MB** |

*Measured as RSS for the whole process tree on Linux (Hardware OpenGL, AMD/Intel Mesa driver). The CPU/RAM indicator in the top bar sums Kodemo, the WebView helper, the Qwen server and any terminal child process.*

---

## Alpha release notes

This Alpha refresh focuses on the details that make the editor feel finished:

- **Preview panel** keeps a stable width until you drag its left grab strip, scrolls vertically with the wheel, and no longer grows while hovered.
- **Editor input** accepts dead keys and composed diacritics (for example `á`, `é`, `ç`) on X11, including empty pre-edit events.
- **Ghost autocomplete** is drawn as an opaque rounded chip with a border on one line, placed after existing text, so the preview never covers source as translucent ghost text; Tab still inserts the full multi-line suggestion.
- **Bootstrap 5 snippets** accept the exact `bs5` trigger, include the trigger in each completion, and display readable trigger labels in the popup.
- **Video hover previews** play the video with ffmpeg instead of freezing on one frame, loop while hovered, and stop the decoder when the pointer leaves.
- **Setup completion** places “Your setup is done!” exactly in the center of the window, both horizontally and vertically.
- **UI sounds** use preloaded PCM WAV clips with low-latency players (`pw-play`, `paplay`, `aplay`, then `mpv`/`ffplay`), so success and error cues start without the previous MP3 delay.

---

## License

Kodemo is dual-licensed under **MIT OR Apache-2.0**. See `LICENSE-MIT` and `LICENSE-APACHE`.

Bundled third-party assets keep their own licenses:

- **Inter**, **JetBrains Mono**, **Space Grotesk** — SIL Open Font License 1.1;
- **Phosphor Icons** — MIT;
- **llama.cpp**, when bundled in a package — MIT.

The local Qwen model is downloaded separately and is subject to the Qwen license.
