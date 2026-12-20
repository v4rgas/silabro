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
    let legacy = base.join("yappr");
    let current = base.join("silabro");
    let dir = if legacy.is_dir() && !current.exists() {
        legacy
    } else {
        current
    };
    Ok(dir.join(name))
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

// YAD uses plain text for menu labels. Reserve the same gutter for unchecked rows.
fn mark(selected: bool) -> &'static str {
    if selected {
        "✓\u{2002}\u{2002}"
    } else {
        "\u{2003}\u{2002}\u{2009}"
    }
}

fn menu(current: &str) -> String {
    LANGS
        .iter()
        .map(|(id, label)| {
            let mark = mark(*id == current);
            format!("{mark}{label}!silabro --language {id}")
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
            .join("silabro-tray.sock"),
    )
}
pub fn request_change() -> Result<()> {
    UnixDatagram::unbound()?
        .send_to(b"pick", socket()?)
        .context("Start the Silabro tray first")?;
    Ok(())
}

pub fn show() -> Result<()> {
    let dir = PathBuf::from(env::var_os("XDG_RUNTIME_DIR").context("Missing XDG_RUNTIME_DIR")?);
    let lock = fs::File::create(dir.join("silabro-tray.lock"))?;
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
            &format!("--css={}", include_str!("tray.css")),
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
    let mut updater = crate::updates::Updater::managed();
    let mut hud = crate::hud::Hud::new().ok();
    let (mut rows, mut costs) = crate::usage::summary();
    let mut refresh = std::time::Instant::now();
    State::Idle.render(&mut pipe, &dir, &label, &costs)?;
    while tray.try_wait()?.is_none() {
        if busy.as_ref().is_some_and(|t| t.is_finished()) {
            let result = busy
                .take()
                .unwrap()
                .join()
                .unwrap_or_else(|_| Err(anyhow::anyhow!("Dictation failed")));
            for _ in events.try_iter() {}
            (rows, costs) = crate::usage::summary();
            ticks = 0;
            state = match result {
                Ok(()) => State::Idle,
                Err(e) => State::Error(e.to_string()),
            };
            state.render(&mut pipe, &dir, &label, &costs)?;
        } else if busy.is_some() {
            if let Some(next) = events.try_iter().last() {
                if std::mem::discriminant(&state) != std::mem::discriminant(&next) {
                    frame = 0;
                    next.render(&mut pipe, &dir, &label, &costs)?;
                }
                state = next;
            }
            if ticks.is_multiple_of(3) {
                state.advance(&mut pipe, &dir, &mut frame)?;
            }
        }
        if let Some(view) = hud.as_mut()
            && let Err(e) = view.update(&state)
        {
            eprintln!("HUD disabled: {e}");
            hud = None;
        }
        if requests.recv(&mut [0; 8]).is_ok() && busy.is_none() {
            State::Picking.render(&mut pipe, &dir, &label, &costs)?;
            state = match crate::shortcut::change(&mut key, &mut x) {
                Ok(()) => State::Idle,
                Err(e) => State::Error(e.to_string()),
            };
            label = key.label();
            state.render(&mut pipe, &dir, &label, &costs)?;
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
            if refresh.elapsed() >= Duration::from_secs(10) {
                (rows, costs) = crate::usage::summary();
                refresh = std::time::Instant::now();
            }
            let mut update_item = String::new();
            if let Some(manager) = updater.as_mut() {
                use std::os::unix::process::CommandExt;
                match manager.tick(busy.is_none() && !down) {
                    Ok(Some(exe)) => {
                        let _ = tray.kill();
                        let _ = tray.wait();
                        drop(x);
                        drop(lock);
                        return Err(Command::new(exe).arg("--tray").exec().into());
                    }
                    Err(err) => eprintln!("Update failed: {err}"),
                    _ => {}
                }
                update_item = format!(
                    "|{}Automatic updates!silabro --toggle-updates",
                    mark(crate::updates::enabled()?)
                );
            }
            let code = language()?;
            let check = mark(enabled()?);
            let items = format!(
                "Shortcut\u{2003}\u{2003}{label}!silabro --shortcut|Formatting prompt…!silabro --prompt|Groq API key…!silabro --key|{check}Start at login!silabro --toggle-startup{update_item}||{}||{rows}",
                menu(code)
            );
            if items != last {
                writeln!(pipe, "menu:{items}")?;
                if matches!(state, State::Idle) {
                    writeln!(pipe, "tooltip:Silabro · Hold {label} to talk · {costs}")?;
                }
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
    let items = menu("es");
    assert_eq!(items.matches('✓').count(), 1);
    let mut rows = items.split('|');
    for (id, name) in LANGS {
        let row = rows.next().unwrap();
        assert_eq!(row.starts_with('✓'), id == "es");
        assert!(row.ends_with(&format!("{name}!silabro --language {id}")));
    }
}
