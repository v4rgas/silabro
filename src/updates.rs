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
        })
    }

    pub fn tick(&mut self, idle: bool) -> Result<Option<&PathBuf>> {
        if let Some(process) = self.process.as_mut()
            && let Some(status) = process.try_wait()?
        {
            self.ready = status.code() == Some(10);
            self.process = None;
        }
        if !idle {
            return Ok(None);
        }
        if self.ready {
            return Ok(Some(&self.executable));
        }
        if self.process.is_none() && Instant::now() >= self.next {
            self.next = Instant::now() + Duration::from_secs(6 * 3600);
            if enabled()? {
                self.process = Some(
                    Command::new(&self.script)
                        .arg("--update")
                        .stdin(Stdio::null())
                        .spawn()?,
                );
            }
        }
        Ok(None)
    }
}
