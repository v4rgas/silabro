use crate::tray::config;
use anyhow::{Context, Result, ensure};
use std::{fs, process::Command};

fn choices() -> impl Iterator<Item = (&'static str, &'static str)> {
    include_str!("languages.txt")
        .lines()
        .map(|line| line.split_once(' ').unwrap())
}

fn load() -> Result<String> {
    match fs::read_to_string(config("language")?) {
        Ok(value) => Ok(value),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(String::new()),
        Err(e) => Err(e.into()),
    }
}

fn preferred(value: &str) -> impl Iterator<Item = (&'static str, &'static str)> + '_ {
    choices().filter(move |(id, _)| value.split_whitespace().any(|code| code == *id))
}

fn single_language(value: &str) -> Option<&'static str> {
    let mut codes = preferred(value).map(|(code, _)| code);
    let code = codes.next()?;
    codes.next().is_none().then_some(code)
}

pub fn language() -> Result<Option<&'static str>> {
    Ok(single_language(&load()?))
}

pub fn save(value: &str) -> Result<()> {
    let value = if value == "auto" { "" } else { value };
    for code in value.split_whitespace() {
        ensure!(
            choices().any(|(id, _)| id == code),
            "Unknown language {code}"
        );
    }
    let path = config("language")?;
    fs::create_dir_all(path.parent().unwrap())?;
    let tmp = path.with_extension(format!("{}.tmp", std::process::id()));
    fs::write(&tmp, value)?;
    fs::rename(tmp, path)?;
    Ok(())
}

pub fn edit() -> Result<()> {
    let value = load()?;
    let selected: Vec<_> = preferred(&value).collect();
    let mut dialog = Command::new("yad");
    dialog.args([
        "--list",
        "--checklist",
        "--center",
        "--window-type=dialog",
        "--title=Silabro · Dictation language",
        "--text=Select one language to set it. Zero or multiple selections use automatic detection.",
        "--width=390",
        "--height=480",
        "--borders=14",
        "--no-headers",
        "--column=",
        "--column=Code",
        "--column=Language",
        "--hide-column=2",
        "--print-column=2",
        "--separator=",
        "--search-column=3",
        "--button=Cancel:1",
        "--button=Save:0",
    ]);
    for (id, name) in choices() {
        dialog.args([
            if selected.contains(&(id, name)) {
                "TRUE"
            } else {
                "FALSE"
            },
            id,
            name,
        ]);
    }
    let result = dialog
        .output()
        .context("Could not open preferred languages")?;
    if result.status.success() {
        save(std::str::from_utf8(&result.stdout)?.trim())?;
    }
    Ok(())
}

#[test]
fn preferences_accept_legacy_settings_and_multiple_choices() {
    assert_eq!(single_language("auto"), None);
    assert_eq!(single_language(""), None);
    assert_eq!(single_language("es"), Some("es"));
    assert_eq!(single_language("es es"), Some("es"));
    assert_eq!(single_language("en es"), None);
    assert_eq!(preferred("auto").count(), 0);
    assert_eq!(preferred("").count(), 0);
    assert_eq!(preferred("es").next(), Some(("es", "Spanish")));
    assert_eq!(
        preferred("en\nes\nen").collect::<Vec<_>>(),
        [("en", "English"), ("es", "Spanish")]
    );
}
