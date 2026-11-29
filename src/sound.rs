//! Tiny best-effort UI sounds. The clips are tiny PCM WAVs so playback starts
//! immediately instead of waiting for an MP3 decoder to spin up.

use crate::settings::home_dir;
use std::fs;
use std::path::PathBuf;
use std::process::{Command, Stdio};

#[derive(Clone, Copy, Debug)]
pub enum Sound {
    Success,
    Error,
    Crash,
}

impl Sound {
    fn bytes(self) -> &'static [u8] {
        match self {
            Self::Success => include_bytes!("../assets/sounds/success.wav"),
            Self::Error => include_bytes!("../assets/sounds/error.wav"),
            Self::Crash => include_bytes!("../assets/sounds/crash.wav"),
        }
    }

    fn name(self) -> &'static str {
        match self {
            Self::Success => "success.wav",
            Self::Error => "error.wav",
            Self::Crash => "crash.wav",
        }
    }
}

/// Write the clips before the first cue so the first sound is as instant as
/// the rest.
pub fn preload() {
    let _ = materialize(Sound::Success);
    let _ = materialize(Sound::Error);
    let _ = materialize(Sound::Crash);
}

pub fn play(sound: Sound) {
    let Ok(path) = materialize(sound) else {
        return;
    };
    // pw-play/paplay/aplay start in a few milliseconds for PCM and request a
    // small device latency. The decoder players stay as a last resort.
    let players: &[(&str, &[&str])] = &[
        ("pw-play", &["--latency", "20ms"]),
        ("paplay", &["--latency-msec=25"]),
        ("aplay", &["-q", "-B", "50000"]),
        ("mpv", &["--no-video", "--really-quiet", "--no-terminal"]),
        ("ffplay", &["-nodisp", "-autoexit", "-loglevel", "quiet"]),
    ];
    for (program, args) in players {
        let child = Command::new(program)
            .args(*args)
            .arg(&path)
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .spawn();
        if child.is_ok() {
            return;
        }
    }
}

fn materialize(sound: Sound) -> Result<PathBuf, std::io::Error> {
    let dir = home_dir().join(".cache/kodemo/sounds");
    fs::create_dir_all(&dir)?;
    let path = dir.join(sound.name());
    if fs::metadata(&path).map(|meta| meta.len()).unwrap_or(0) != sound.bytes().len() as u64 {
        fs::write(&path, sound.bytes())?;
    }
    Ok(path)
}
