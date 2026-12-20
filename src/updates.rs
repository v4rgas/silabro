// Run the managed installer off the tray thread. Never pull in the user's
// development checkout. Only the tray decides when it is safe to relaunch.
use crate::tray::config;
use anyhow::Result;
use std::{
    env, fs,
    path::PathBuf,
    process::{Child, Command, Stdio},
    time::{Duration, Instant},
};

pub fn enabled() -> Result<bool> {
    Ok(!config("disable-updates")?.exists())
}

pub fn toggle() -> Result<()> {
    let path = config("disable-updates")?;
    if enabled()? {
        fs::create_dir_all(path.parent().unwrap())?;
        fs::write(path, "")?;
    } else {
        fs::remove_file(path)?;
    }
    Ok(())
}

pub struct Updater {
    next: Instant,
    process: Option<Child>,
    executable: PathBuf,
    script: PathBuf,
    ready: bool,
    pub label: &'static str,
}

impl Updater {
    pub fn managed() -> Option<Self> {
        let home = PathBuf::from(env::var_os("HOME")?);
        let executable = home.join(".local/bin/silabro");
        let script = home.join(".local/share/silabro/source/install.sh");
        if !script.is_file() || env::current_exe().ok()? != executable {
            return None;
        }
        Some(Self {
            next: Instant::now() + Duration::from_secs(30),
            process: None,
            executable,
            script,
            ready: false,
            label: "Check for updates now",
        })
    }

    pub fn check_now(&mut self) -> Result<()> {
        if self.process.is_some() || self.ready {
            return Ok(());
        }
        self.next = Instant::now() + Duration::from_secs(6 * 3600);
        self.label = "Update failed · Retry";
        self.process = Some(
            Command::new(&self.script)
                .arg("--update")
                .stdin(Stdio::null())
                .spawn()?,
        );
        self.label = "Checking for updates…";
        Ok(())
    }

    pub fn tick(&mut self, idle: bool) -> Result<Option<&PathBuf>> {
        if let Some(process) = self.process.as_mut()
            && let Some(status) = process.try_wait()?
        {
            self.ready = status.code() == Some(10);
            self.label = match status.code() {
                Some(10) => "Restarting when idle…",
                Some(0) => "Up to date · Check again",
                _ => "Update failed · Retry",
            };
            self.process = None;
        }
        if !idle {
            return Ok(None);
        }
        if self.ready {
            return Ok(Some(&self.executable));
        }
        if self.process.is_none() && Instant::now() >= self.next {
            if enabled()? {
                self.check_now()?;
            } else {
                self.next = Instant::now() + Duration::from_secs(6 * 3600);
            }
        }
        Ok(None)
    }
}

#[test]
fn manual_update_runs_once_and_restarts_only_when_idle() -> Result<()> {
    use std::os::unix::fs::PermissionsExt;
    let dir = env::temp_dir().join(format!("silabro-update-{}", std::process::id()));
    fs::create_dir(&dir)?;
    let script = dir.join("install.sh");
    fs::write(
        &script,
        "#!/bin/sh\n[ \"$1\" = --update ] || exit 1\nexit 10\n",
    )?;
    fs::set_permissions(&script, fs::Permissions::from_mode(0o700))?;
    let mut updater = Updater {
        next: Instant::now() + Duration::from_secs(3600),
        process: None,
        executable: PathBuf::from("silabro"),
        script: script.clone(),
        ready: false,
        label: "",
    };
    updater.check_now()?;
    let pid = updater.process.as_ref().unwrap().id();
    updater.check_now()?;
    assert_eq!(updater.process.as_ref().unwrap().id(), pid);
    updater.process.as_mut().unwrap().wait()?;
    fs::remove_file(script)?;
    fs::remove_dir(dir)?;
    assert!(updater.tick(false)?.is_none());
    assert_eq!(updater.tick(true)?, Some(&PathBuf::from("silabro")));
    Ok(())
}
