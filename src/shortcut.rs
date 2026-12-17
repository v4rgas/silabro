use crate::tray::config;
use anyhow::{Context, Result, bail, ensure};
use std::{
    fs,
    process::Command,
    thread,
    time::{Duration, Instant},
};
use x11rb::{
    connection::Connection,
    protocol::{Event, xproto::*},
    rust_connection::RustConnection,
};

const MODS: u16 = 1 | 4 | 8 | 64 | 128;
#[derive(Clone, Copy, PartialEq, Debug)]
pub struct Shortcut {
    pub code: u8,
    mods: u16,
}

impl Shortcut {
    pub fn default_key() -> Self {
        Self { code: 65, mods: 4 }
    }
    pub fn load() -> Result<Self> {
        let Ok(s) = fs::read_to_string(config("shortcut")?) else {
            return Ok(Self::default_key());
        };
        let (a, b) = s.split_once(' ').context("Invalid shortcut")?;
        let key = Self {
            code: a.parse()?,
            mods: b.parse()?,
        };
        ensure!(key.code >= 8 && key.mods & !MODS == 0, "Invalid shortcut");
        Ok(key)
    }
    pub fn label(self) -> String {
        let names = Command::new("xmodmap").arg("-pke").output().ok();
        let line = names
            .as_ref()
            .map(|o| String::from_utf8_lossy(&o.stdout))
            .unwrap_or_default();
        let key = line
            .lines()
            .find(|s| s.split_whitespace().nth(1).and_then(|n| n.parse().ok()) == Some(self.code))
            .and_then(|s| s.split_whitespace().nth(3))
            .unwrap_or("");
        let mut parts = Vec::new();
        for (bit, name) in [
            (4, "Ctrl"),
            (8, "Alt"),
            (1, "Shift"),
            (64, "Super"),
            (128, "AltGr"),
        ] {
            if self.mods & bit != 0 {
                parts.push(name.to_string())
            }
        }
        parts.push(match key {
            "space" => "Space".into(),
            "Control_R" => "Right Ctrl".into(),
            "Control_L" => "Left Ctrl".into(),
            "" => format!("Key {}", self.code),
            k if k.len() == 1 => k.to_uppercase(),
            k => k.replace('_', " "),
        });
        parts.join(" + ")
    }
    pub fn held(self, x: &RustConnection) -> Result<bool> {
        let keys = x.query_keymap()?.reply()?.keys;
        let root = x.setup().roots[0].root;
        let mods = u16::from(x.query_pointer(root)?.reply()?.mask);
        Ok(keys[self.code as usize / 8] & (1 << (self.code % 8)) != 0
            && mods & self.mods == self.mods)
    }
    // Each binding has its own connection. A failed grab leaves the old binding intact.
    pub fn bind(self) -> Result<RustConnection> {
        let (x, n) = x11rb::connect(None)?;
        let root = x.setup().roots[n].root;
        for locks in [0, 2, 16, 18] {
            x.grab_key(
                false,
                root,
                (self.mods | locks).into(),
                self.code,
                GrabMode::ASYNC,
                GrabMode::ASYNC,
            )?
            .check()
            .context("Shortcut already in use. Choose another key.")?;
        }
        Ok(x)
    }
}

fn capture() -> Result<Option<Shortcut>> {
    let (x, n) = x11rb::connect(None)?;
    let mods = x.get_modifier_mapping()?.reply()?.keycodes;
    let root = x.setup().roots[n].root;
    let status = x
        .grab_keyboard(false, root, 0u32, GrabMode::ASYNC, GrabMode::ASYNC)?
        .reply()?
        .status;
    ensure!(
        status == GrabStatus::SUCCESS,
        "Close other menus and try again"
    );
    let start = Instant::now();
    let mut modifier = None;
    while start.elapsed() < Duration::from_secs(10) {
        match x.poll_for_event()? {
            Some(Event::KeyPress(e)) => {
                if e.detail == 9 {
                    return Ok(None);
                }
                let key = Shortcut {
                    code: e.detail,
                    mods: u16::from(e.state) & MODS,
                };
                if !mods.contains(&e.detail) {
                    return Ok(Some(key));
                }
                if modifier.is_none() {
                    modifier = Some(key)
                }
            }
            Some(Event::KeyRelease(e)) if modifier.is_some_and(|m| m.code == e.detail) => {
                return Ok(modifier);
            }
            _ => thread::sleep(Duration::from_millis(10)),
        }
    }
    bail!("No key detected. Fn may be handled by your keyboard. Try F8 or Right Ctrl.")
}

pub fn change(current: &mut Shortcut, conn: &mut RustConnection) -> Result<()> {
    let Some(new) = capture()? else {
        return Ok(());
    };
    if new != *current {
        let next = new.bind()?;
        let path = config("shortcut")?;
        fs::create_dir_all(path.parent().unwrap())?;
        let tmp = path.with_extension("tmp");
        fs::write(&tmp, format!("{} {}", new.code, new.mods))?;
        fs::rename(tmp, path)?;
        *current = new;
        *conn = next;
    }
    Ok(())
}
