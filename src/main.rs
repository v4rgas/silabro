mod hud;
mod indicator;
mod prompt;
mod rules;
mod updates;
mod usage;
use indicator::State;
mod shortcut;
use shortcut::Shortcut;
mod groq;
mod languages;
mod tray;
use anyhow::{Context, Result, bail, ensure};
use enigo::{Enigo, Keyboard, Settings};
use std::{
    env,
    io::{Read, Write},
    process::{Command, Stdio},
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
        mpsc,
    },
    thread,
    time::{Duration, Instant},
};
use x11rb::{protocol::xproto::ConnectionExt, rust_connection::RustConnection};

// Keep the original keyring identifier so existing credentials still work.
const KEYRING_ID: &str = "dicta";

fn key() -> Result<Option<String>> {
    let out = Command::new("secret-tool")
        .args(["lookup", "application", KEYRING_ID, "provider", "groq"])
        .output()?;
    if out.status.success() && !out.stdout.is_empty() {
        return Ok(Some(String::from_utf8(out.stdout)?.trim().to_owned()));
    }
    setup_key()?;
    Ok(None)
}

fn valid_key(s: &str) -> bool {
    s.strip_prefix("gsk_").is_some_and(|v| {
        !v.is_empty()
            && v.chars()
                .all(|c| c.is_ascii_alphanumeric() || c == '_' || c == '-')
    })
}

fn setup_key() -> Result<()> {
    let mut error = "";
    let secret = loop {
        let out = Command::new("zenity")
            .args([
                "--entry",
                "--hide-text",
                "--width=470",
                "--title=Silabro · Groq API key",
                "--extra-button=Open Groq Console",
                "--ok-label=Save key",
                "--cancel-label=Cancel",
                &format!(
                    r#"--text=Connect Silabro to Groq

Silabro sends your speech to Groq for transcription
and your text for cleanup. API usage may incur charges.

1. Create a key at https://console.groq.com/keys
2. Paste only the key below. It starts with gsk_.

This is not your computer password. Saving replaces
the key in your Linux keyring. Cancel keeps it unchanged.

{error}Groq API key"#
                ),
            ])
            .output()?;
        if !out.status.success() {
            if out.stdout.trim_ascii() == b"Open Groq Console" {
                Command::new("xdg-open")
                    .arg("https://console.groq.com/keys")
                    .status()?;
                continue;
            }
            return Ok(());
        }
        let value = String::from_utf8(out.stdout)?.trim().to_string();
        if valid_key(&value) {
            break value;
        }
        error = "Check the gsk_ prefix. Remove spaces, quotes and labels.\n\n";
    };
    let mut p = Command::new("secret-tool")
        .args([
            "store",
            "--label=Silabro · Groq",
            "application",
            KEYRING_ID,
            "provider",
            "groq",
        ])
        .stdin(Stdio::piped())
        .spawn()?;
    p.stdin
        .take()
        .unwrap()
        .write_all(secret.trim().as_bytes())?;
    ensure!(p.wait()?.success(), "Could not save to the keyring");
    Ok(())
}

// 20 ms per frame. Keep 160 ms before the first voiced frame.
#[derive(Default)]
struct Phrase {
    pcm: Vec<i16>,
    voiced: usize,
    quiet: usize,
}
impl Phrase {
    fn push(&mut self, frame: &[i16]) -> Option<Vec<i16>> {
        let power: i64 = frame.iter().map(|&s| i64::from(s).pow(2)).sum();
        if power > 320 * 260 * 260 {
            self.voiced += 1;
            self.quiet = 0;
        } else {
            self.quiet += 1;
        }
        self.pcm.extend_from_slice(frame);
        if self.voiced == 0 && self.pcm.len() > 320 * 8 {
            self.pcm.drain(..320);
        }
        if self.voiced > 0 && (self.quiet >= 30 || self.pcm.len() >= 16000 * 12) {
            self.finish()
        } else {
            None
        }
    }
    fn finish(&mut self) -> Option<Vec<i16>> {
        let p = std::mem::take(self);
        (p.voiced >= 6).then_some(p.pcm)
    }
}
fn focus(x: &RustConnection) -> Result<u32> {
    Ok(x.get_input_focus()?.reply()?.focus)
}
fn plain(text: &str) -> String {
    text.split_whitespace()
        .collect::<Vec<_>>()
        .join(" ")
        .chars()
        .filter(|c| !c.is_control())
        .collect()
}
fn insert(x: &RustConnection, target: u32, text: &str) -> Result<()> {
    let mut keyboard = Enigo::new(&Settings::default()).context("No X11 keyboard")?;
    for chunk in text.chars().collect::<Vec<_>>().chunks(12) {
        ensure!(focus(x)? == target, "Focus changed");
        ensure!(
            x.query_keymap()?.reply()?.keys.iter().all(|&b| b == 0),
            "Release the keyboard while dictating"
        );
        keyboard
            .text(&chunk.iter().collect::<String>())
            .map_err(|_| anyhow::anyhow!("X11 typing failed"))?;
    }
    Ok(())
}

fn run() -> Result<()> {
    let args: Vec<_> = env::args().skip(1).collect();
    match args.as_slice() {
        [flag] if flag == "--tray" => tray::show(),
        [flag] if flag == "--language" => languages::edit(),
        [flag, code] if flag == "--language" => languages::save(code),
        [flag] if flag == "--usage" => usage::show(),
        [flag] if flag == "--prompt" => prompt::edit(false),
        [flag] if flag == "--rules" => prompt::edit(true),
        [flag] if flag == "--key" => setup_key(),
        [flag] if flag == "--shortcut" => tray::request(b"pick"),
        [flag] if flag == "--update" => tray::request(b"update"),
        [flag] if flag == "--toggle-updates" => updates::toggle(),
        [flag] if flag == "--toggle-startup" => tray::toggle_startup(),
        [flag] if flag == "--autostart" => {
            if tray::enabled()? {
                tray::show()
            } else {
                Ok(())
            }
        }
        [] => tray::show(),
        _ => bail!(
            "Usage: silabro [--tray | --usage | --prompt | --rules | --key | --shortcut | --language [code|auto] | --toggle-startup | --update | --toggle-updates]"
        ),
    }
}
fn dictate(shortcut: Shortcut, state: &mpsc::Sender<State>) -> Result<()> {
    let (x, _) = x11rb::connect(None)?;
    let target = focus(&x)?;
    let Some(key) = key()? else { return Ok(()) };
    ensure!(target > 1, "Focus a text field");
    let language = languages::language()?;
    let prompt = prompt::load()?;
    let rules = prompt::load_rules()?;
    let client = groq::client()?;
    ensure!(focus(&x)? == target, "Refocus the text field");
    if !shortcut.held(&x)? {
        return Ok(());
    }
    let mut mic = Command::new("parec")
        .args([
            "--raw",
            "--format=s16le",
            "--rate=16000",
            "--channels=1",
            "--latency-msec=40",
        ])
        .stdout(Stdio::piped())
        .spawn()
        .context("Could not start parec")?;
    let _ = state.send(State::Recording(0));
    let mut audio = mic.stdout.take().unwrap();
    let (tx, rx) = mpsc::sync_channel::<Vec<i16>>(4);
    let cancelled = Arc::new(AtomicBool::new(false));
    let cancel = cancelled.clone();
    let worker = thread::spawn(move || -> Result<String> {
        let mut phrases = Vec::new();
        for pcm in rx {
            if cancel.load(Ordering::Relaxed) {
                break;
            }
            let raw = groq::transcribe(&client, &key, &pcm, language)?;
            if raw.is_empty() {
                continue;
            }
            if cancel.load(Ordering::Relaxed) {
                break;
            }
            let text = plain(&groq::clean(&client, &key, &raw, &prompt).unwrap_or(raw));
            if cancel.load(Ordering::Relaxed) {
                break;
            }
            if text.is_empty() {
                continue;
            }
            phrases.push(text);
        }
        rules::apply(&rules, phrases.join(" "))
    });
    let (frames, input) = mpsc::sync_channel(50);
    thread::spawn(move || {
        let mut bytes = [0u8; 640];
        while audio.read_exact(&mut bytes).is_ok() {
            if frames.send(bytes).is_err() {
                break;
            }
        }
    });
    let result = (|| -> Result<()> {
        let (watch, _) = x11rb::connect(None)?;
        let started = Instant::now();
        let mut p = Phrase::default();
        while shortcut.held(&watch)?
            && started.elapsed() < Duration::from_secs(120)
            && !worker.is_finished()
        {
            ensure!(
                focus(&watch)? == target,
                "Focus changed. Dictation canceled."
            );
            match input.recv_timeout(Duration::from_millis(30)) {
                Ok(bytes) => {
                    let frame: [i16; 320] = std::array::from_fn(|i| {
                        i16::from_le_bytes([bytes[2 * i], bytes[2 * i + 1]])
                    });
                    let _ = state.send(State::level(&frame));
                    if let Some(pcm) = p.push(&frame) {
                        ensure!(tx.try_send(pcm).is_ok(), "Groq is falling behind");
                    }
                }
                Err(mpsc::RecvTimeoutError::Timeout) => continue,
                Err(_) => bail!("Microphone disconnected"),
            }
        }
        if let Some(pcm) = p.finish() {
            ensure!(tx.try_send(pcm).is_ok(), "Dictation queue full")
        }
        Ok(())
    })();
    if result.is_err() {
        cancelled.store(true, Ordering::Relaxed)
    }
    let _ = mic.kill();
    let _ = mic.wait();
    drop(tx);

    let _ = state.send(State::Processing);
    let text = worker
        .join()
        .map_err(|_| anyhow::anyhow!("Dictation failed"))??;
    result?;
    if !text.is_empty() {
        for _ in 0..100 {
            if x.query_keymap()?.reply()?.keys.iter().all(|&b| b == 0) {
                break;
            }
            thread::sleep(Duration::from_millis(20));
        }
        insert(&x, target, &text)?;
    }

    Ok(())
}

fn main() -> std::process::ExitCode {
    if let Err(e) = run() {
        eprintln!("{e}");
        return std::process::ExitCode::FAILURE;
    }
    std::process::ExitCode::SUCCESS
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn silence_and_clicks_are_ignored() {
        let mut p = Phrase::default();
        p.push(&[2000; 320]);
        for _ in 0..500 {
            assert!(p.push(&[0; 320]).is_none())
        }
        assert!(p.finish().is_none());
    }
    #[test]
    fn pause_or_stop_flushes_once() {
        let mut p = Phrase::default();
        for _ in 0..20 {
            p.push(&[900; 320]);
        }
        for _ in 0..29 {
            assert!(p.push(&[0; 320]).is_none())
        }
        assert!(p.push(&[0; 320]).is_some());
        assert!(p.finish().is_none());
        for _ in 0..20 {
            p.push(&[900; 320]);
        }
        assert!(p.finish().is_some());
    }
    #[test]
    fn no_enter() {
        assert_eq!(plain("hello\nhow\tare you\r\0"), "hello how are you ");
    }
    #[test]
    #[ignore = "only under Xvfb with a focused test field"]
    fn virtual_screen() {
        let (x, _) = x11rb::connect(None).unwrap();
        let window = focus(&x).unwrap();
        assert!(window > 1);
        assert!(insert(&x, window + 1, "error").is_err());
        insert(&x, window, "What's new? Café! PR #517 in demo-app.").unwrap();
    }
}
