use crate::{Shortcut, State};
use anyhow::{Context, Result};
use std::os::unix::net::UnixDatagram;
use std::sync::mpsc;
use std::{
    env, fs,
    io::Write,
    path::PathBuf,
    process::{Command, Stdio},
    thread,
    time::Duration,
};
use x11rb::connection::Connection;
use x11rb::protocol::Event;

const LANGS: [(&str, &str); 3] = [
    ("en", "English"),
    ("es", "Spanish"),
    ("auto", "Auto-detect"),
];

pub fn config(name: &str) -> Result<PathBuf> {
    let base = env::var_os("XDG_CONFIG_HOME")
        .map(PathBuf::from)
        .or_else(|| env::var_os("HOME").map(|h| PathBuf::from(h).join(".config")))
        .context("No config directory")?;
    Ok(base.join("yappr").join(name))
}

pub fn language() -> Result<&'static str> {
    let code = match fs::read_to_string(config("language")?) {
        Ok(s) => s,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok("en"),
        Err(e) => return Err(e.into()),
    };
    LANGS
        .iter()
        .find(|(id, _)| *id == code.trim())
        .map(|p| p.0)
        .context("Unknown dictation language")
}

pub fn select(code: &str) -> Result<()> {
    LANGS
        .iter()
        .find(|(id, _)| *id == code)
        .context("Choose en, es or auto")?;
    let path = config("language")?;
    fs::create_dir_all(path.parent().unwrap())?;
    let tmp = path.with_extension("tmp");
    fs::write(&tmp, code)?;
    fs::rename(tmp, path)?;
    Ok(())
}

fn menu(current: &str) -> String {
    LANGS
        .iter()
        .map(|(id, label)| {
            let mark = if *id == current { "✓ " } else { "" };
            format!("{mark}{label}!yappr --language {id}")
        })
        .collect::<Vec<_>>()
        .join("|")
}

pub fn enabled() -> Result<bool> {
    Ok(!config("disable-startup")?.exists())
}
pub fn toggle_startup() -> Result<()> {
    let path = config("disable-startup")?;
    if enabled()? {
        fs::create_dir_all(path.parent().unwrap())?;
        fs::write(path, "")?;
    } else {
        fs::remove_file(path)?;
    }
    Ok(())
}
fn socket() -> Result<PathBuf> {
    Ok(
        PathBuf::from(env::var_os("XDG_RUNTIME_DIR").context("Missing runtime directory")?)
            .join("yappr-tray.sock"),
    )
}
pub fn request_change() -> Result<()> {
    UnixDatagram::unbound()?
        .send_to(b"pick", socket()?)
        .context("Start the Yappr tray first")?;
    Ok(())
}

pub fn show() -> Result<()> {
    let dir = PathBuf::from(env::var_os("XDG_RUNTIME_DIR").context("Missing XDG_RUNTIME_DIR")?);
    let lock = fs::File::create(dir.join("yappr-tray.lock"))?;
    if lock.try_lock().is_err() {
        return Ok(());
    }
    let _ = fs::remove_file(socket()?);
    let requests = UnixDatagram::bind(socket()?)?;
    requests.set_nonblocking(true)?;
    let mut key = Shortcut::load()?;
    let mut x = key.bind().or_else(|_| {
        key = Shortcut::default_key();
        key.bind()
    })?;
    let mut label = key.label();
    let mut paths = vec![env::current_exe()?.parent().unwrap().to_owned()];
    paths.extend(env::split_paths(&env::var_os("PATH").unwrap_or_default()));
    State::install(&dir)?;
    let mut tray = Command::new("yad")
        .env("PATH", env::join_paths(paths)?)
        .args([
            "--notification",
            "--listen",
            "--no-middle",
            "--command=menu",
            &format!("--image={}", State::Idle.path(&dir, 0).display()),
        ])
        .stdin(Stdio::piped())
        .spawn()?;
    let mut pipe = tray.stdin.take().unwrap();
    let mut last = String::new();
    let (tx, events) = mpsc::channel::<State>();
    let mut busy: Option<thread::JoinHandle<Result<()>>> = None;
    let mut down = false;
    let mut ticks: usize = 0;
    let mut frame = 0;
    let mut state = State::Idle;
    State::Idle.render(&mut pipe, &dir, &label)?;
    while tray.try_wait()?.is_none() {
        if busy.as_ref().is_some_and(|t| t.is_finished()) {
            let result = busy
                .take()
                .unwrap()
                .join()
                .unwrap_or_else(|_| Err(anyhow::anyhow!("Dictation failed")));
            for _ in events.try_iter() {}
            state = match result {
                Ok(()) => State::Idle,
                Err(e) => State::Error(e.to_string()),
            };
            state.render(&mut pipe, &dir, &label)?;
        } else if busy.is_some() {
            if let Some(next) = events.try_iter().last() {
                if std::mem::discriminant(&state) != std::mem::discriminant(&next) {
                    frame = 0;
                    next.render(&mut pipe, &dir, &label)?;
                }
                state = next;
            }
            if ticks.is_multiple_of(3) {
                state.advance(&mut pipe, &dir, &mut frame)?;
            }
        }
        if requests.recv(&mut [0; 8]).is_ok() && busy.is_none() {
            State::Picking.render(&mut pipe, &dir, &label)?;
            state = match crate::shortcut::change(&mut key, &mut x) {
                Ok(()) => State::Idle,
                Err(e) => State::Error(e.to_string()),
            };
            label = key.label();
            state.render(&mut pipe, &dir, &label)?;
            ticks = 0;
        }
        while let Some(event) = x.poll_for_event()? {
            if let Event::KeyPress(e) = event
                && e.detail == key.code
                && !down
                && key.held(&x)?
            {
                down = true;
                if busy.is_none() {
                    let sender = tx.clone();
                    busy = Some(thread::spawn(move || crate::dictate(key, &sender)));
                }
            }
        }
        if down && !key.held(&x)? {
            down = false;
        }
        if ticks == 0 {
            let code = language()?;
            let check = if enabled()? { "✓ " } else { "" };
            let items = format!(
                "Change shortcut…   ({label})!yappr --shortcut|Set or replace Groq API key…!yappr --key|{check}Start at login!yappr --toggle-startup||{}",
                menu(code)
            );
            if items != last {
                writeln!(pipe, "menu:{items}")?;
                pipe.flush()?;
                last = items;
            }
        }
        ticks = (ticks + 1) % 24;
        thread::sleep(Duration::from_millis(20));
    }
    Ok(())
}

#[test]
fn only_selected_language_is_checked() {
    assert_eq!(
        menu("es"),
        "English!yappr --language en|✓ Spanish!yappr --language es|Auto-detect!yappr --language auto"
    );
}
