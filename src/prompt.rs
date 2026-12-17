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

fn read(path: &Path) -> Result<String> {
    match fs::read_to_string(path) {
        Ok(value) if !value.trim().is_empty() => Ok(value),
        Ok(_) => Ok(DEFAULT.trim_end().to_owned()),
        Err(e) if e.kind() == ErrorKind::NotFound => Ok(DEFAULT.trim_end().to_owned()),
        Err(e) => Err(e.into()),
    }
}

pub fn load() -> Result<String> {
    read(&config("prompt.txt")?)
}

fn save(path: &Path, value: &str) -> Result<()> {
    if value == DEFAULT.trim_end() {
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

pub fn edit() -> Result<()> {
    let path = config("prompt.txt")?;
    let mut draft = read(&path)?;
    let mut warning = "";
    loop {
        let mut dialog=Command::new("yad").args([
            "--text-info","--editable","--wrap","--center","--window-type=dialog",
            "--title=Yappr · Formatting prompt","--width=560","--height=370","--borders=16",
            "--margins=12","--fontname=Noto Sans 11",
            &format!("--text=<b>Formatting prompt</b>\nGroq receives these instructions with each dictation fragment.{warning}"),
            "--button=Restore default:2","--button=Cancel:1","--button=Save:0",
        ]).stdin(Stdio::piped()).stdout(Stdio::piped()).spawn().context("Could not open prompt editor")?;
        dialog.stdin.take().unwrap().write_all(draft.as_bytes())?;
        let out = dialog.wait_with_output()?;
        match out.status.code() {
            Some(2) => {
                draft = DEFAULT.trim_end().to_owned();
                warning = "";
            }
            Some(0) => {
                draft = String::from_utf8(out.stdout)?.trim().to_owned();
                if draft.is_empty() {
                    warning = "\nEnter instructions or choose Restore default.";
                    continue;
                }
                if save(&path, &draft).is_ok() {
                    return Ok(());
                }
                warning = "\nCould not save. Check the config directory permissions.";
            }
            _ => return Ok(()),
        }
    }
}

#[test]
fn replaces_and_restores_entire_prompt() {
    let dir = std::env::temp_dir().join(format!("yappr-prompt-test-{}", std::process::id()));
    fs::create_dir(&dir).unwrap();
    let path = dir.join("prompt.txt");
    assert_eq!(read(&path).unwrap(), DEFAULT.trim_end());
    let text = "Keep it short.\nUse Español.";
    save(&path, text).unwrap();
    assert_eq!(read(&path).unwrap(), text);
    save(&path, DEFAULT.trim_end()).unwrap();
    assert!(!path.exists());
    assert_eq!(read(&path).unwrap(), DEFAULT.trim_end());
    fs::remove_dir(dir).unwrap();
}
