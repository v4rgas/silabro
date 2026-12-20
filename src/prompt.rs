use crate::tray::config;
use anyhow::{Context, Result};
use std::{
    fs,
    io::{ErrorKind, Write},
    os::unix::fs::OpenOptionsExt,
    path::Path,
    process::{Command, Stdio},
};

const DEFAULT: &str = include_str!("default-prompt.txt");

fn read(path: &Path, default: &str) -> Result<String> {
    match fs::read_to_string(path) {
        Ok(value) => Ok(value),
        Err(e) if e.kind() == ErrorKind::NotFound => Ok(default.to_owned()),
        Err(e) => Err(e.into()),
    }
}

pub fn load() -> Result<String> {
    read(&config("prompt.txt")?, DEFAULT.trim_end())
}

fn save(path: &Path, value: &str, default: &str) -> Result<()> {
    if value == default {
        match fs::remove_file(path) {
            Err(e) if e.kind() != ErrorKind::NotFound => return Err(e.into()),
            _ => return Ok(()),
        }
    }
    fs::create_dir_all(path.parent().unwrap())?;
    let tmp = path.with_extension(format!("{}.tmp", std::process::id()));
    let mut file = fs::OpenOptions::new()
        .mode(0o600)
        .write(true)
        .create_new(true)
        .open(&tmp)?;
    let result = file
        .write_all(value.as_bytes())
        .and_then(|_| fs::rename(&tmp, path));
    if result.is_err() {
        let _ = fs::remove_file(tmp);
    }
    result?;
    Ok(())
}

pub fn load_rules() -> Result<Vec<crate::rules::Rule>> {
    crate::rules::parse(&read(&config("rules.txt")?, "")?)
}

pub fn edit(rules: bool) -> Result<()> {
    let (path, title, hint, default) = if rules {
        (
            config("rules.txt")?,
            "Output rules",
            "Paste a JSON array. Leave blank to disable.\n[\"lowercase\", {\"pattern\":\"[¿?]\", \"replace\":\"\"}]",
            "",
        )
    } else {
        (
            config("prompt.txt")?,
            "Formatting prompt",
            "Leave blank to use only speech-to-text.",
            DEFAULT.trim_end(),
        )
    };
    let mut draft = read(&path, default)?;
    let mut warning = String::new();
    loop {
        let mut dialog = Command::new("yad")
            .args([
                "--text-info",
                "--editable",
                "--wrap",
                "--center",
                "--window-type=dialog",
                &format!("--title=Silabro · {title}"),
                "--width=560",
                "--height=370",
                "--borders=16",
                "--margins=12",
                "--fontname=Noto Sans 11",
                &format!("--text=<b>{title}</b>\n{hint}{warning}"),
                "--button=Restore default:2",
                "--button=Cancel:1",
                "--button=Save:0",
            ])
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .spawn()
            .context("Could not open editor")?;
        dialog.stdin.take().unwrap().write_all(draft.as_bytes())?;
        let out = dialog.wait_with_output()?;
        match out.status.code() {
            Some(2) => {
                draft = default.to_owned();
                warning.clear();
            }
            Some(0) => {
                draft = String::from_utf8(out.stdout)?.trim().to_owned();
                if rules && let Err(err) = crate::rules::parse(&draft) {
                    warning = format!("\n{err}");
                    continue;
                }
                if save(&path, &draft, default).is_ok() {
                    return Ok(());
                }
                warning = "\nCould not save. Check the config directory permissions.".into();
            }
            _ => return Ok(()),
        }
    }
}

#[test]
fn replaces_and_restores_entire_prompt() {
    let default = DEFAULT.trim_end();
    let dir = std::env::temp_dir().join(format!("silabro-prompt-test-{}", std::process::id()));
    fs::create_dir(&dir).unwrap();
    let path = dir.join("prompt.txt");
    assert_eq!(read(&path, default).unwrap(), default);
    let text = "Keep it short.\nUse Español.";
    save(&path, text, default).unwrap();
    assert_eq!(read(&path, default).unwrap(), text);
    save(&path, "", default).unwrap();
    assert_eq!(read(&path, default).unwrap(), "");
    save(&path, default, default).unwrap();
    assert!(!path.exists());
    assert_eq!(read(&path, default).unwrap(), default);
    fs::remove_dir(dir).unwrap();
}
