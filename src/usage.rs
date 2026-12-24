use crate::tray::config;
use anyhow::Result;
use chrono::Local;
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::{
    fs,
    io::ErrorKind,
    ops::Add,
    path::{Path, PathBuf},
    process::Command,
    sync::atomic::{AtomicBool, Ordering},
};

// USD list prices. Persist costs at request time so future price changes
// do not change old estimates.
const WHISPER_HOUR: f64 = 0.111;
const INPUT_MILLION: f64 = 0.33;
const OUTPUT_MILLION: f64 = 0.71;
static WRITE_FAILED: AtomicBool = AtomicBool::new(false);

/// What requested the transcription. Each mode counts in its own file.
#[derive(Clone, Copy)]
pub enum Mode {
    Dictation,
    Transcribe,
}

#[derive(Default, Clone, Copy, Serialize, Deserialize)]
struct Counts {
    audio_ms: u64,
    billed_ms: u64,
    fragments: u64,
    input: u64,
    cached: u64,
    output: u64,
    missing_usage: u64,
    speech_usd: f64,
    cleanup_usd: f64,
}

impl Add for Counts {
    type Output = Self;
    fn add(self, other: Self) -> Self {
        Self {
            audio_ms: self.audio_ms + other.audio_ms,
            billed_ms: self.billed_ms + other.billed_ms,
            fragments: self.fragments + other.fragments,
            input: self.input + other.input,
            cached: self.cached + other.cached,
            output: self.output + other.output,
            missing_usage: self.missing_usage + other.missing_usage,
            speech_usd: self.speech_usd + other.speech_usd,
            cleanup_usd: self.cleanup_usd + other.cleanup_usd,
        }
    }
}

impl Counts {
    fn speech(&mut self, samples: usize) {
        let ms = samples as u64 / 16;
        let billed = ms.max(10_000);
        self.fragments += 1;
        self.audio_ms += ms;
        self.billed_ms += billed;
        self.speech_usd += billed as f64 * WHISPER_HOUR / 3_600_000.;
    }

    fn cleanup(&mut self, usage: &Value) {
        let (Some(input), Some(output)) = (
            usage["prompt_tokens"].as_u64(),
            usage["completion_tokens"].as_u64(),
        ) else {
            self.missing_usage += 1;
            return;
        };
        let cached = usage["prompt_tokens_details"]["cached_tokens"]
            .as_u64()
            .unwrap_or(0)
            .min(input);
        self.input += input;
        self.cached += cached;
        self.output += output;
        self.cleanup_usd += ((input as f64 - 0.5 * cached as f64) * INPUT_MILLION
            + output as f64 * OUTPUT_MILLION)
            / 1_000_000.;
    }

    fn price(&self) -> String {
        let partial = if self.missing_usage > 0 { "*" } else { "" };
        format!("${:.5}{partial}", self.speech_usd + self.cleanup_usd)
    }

    fn row(&self, title: &str) -> String {
        format!(
            "{title:<10} {:>8}  {:>9}!silabro --usage",
            duration(self.audio_ms),
            self.price()
        )
    }

    fn details(&self, title: &str) -> String {
        format!(
            "<b>{title}    {}</b>\n{} audio · {} billed · {} fragments\nWhisper  ${:.5}     GPT-OSS  ${:.5}\n{} input tokens ({} cached) · {} output tokens",
            self.price(),
            duration(self.audio_ms),
            duration(self.billed_ms),
            self.fragments,
            self.speech_usd,
            self.cleanup_usd,
            self.input,
            self.cached,
            self.output
        )
    }
}

fn duration(ms: u64) -> String {
    let seconds = ms / 1000;
    if seconds >= 3600 {
        format!("{}h {:02}m", seconds / 3600, seconds / 60 % 60)
    } else if ms > 0 && seconds == 0 {
        "<1s".into()
    } else {
        format!("{}m {:02}s", seconds / 60, seconds % 60)
    }
}

#[derive(Serialize, Deserialize, Default)]
struct Usage {
    since: String,
    date: String,
    today: Counts,
    total: Counts,
}

fn date() -> String {
    Local::now().format("%Y-%m-%d").to_string()
}

impl Usage {
    fn read(path: &Path, today: &str) -> Result<Self> {
        let mut usage: Self = match fs::read(path) {
            Ok(bytes) => serde_json::from_slice(&bytes)?,
            Err(e) if e.kind() == ErrorKind::NotFound => Self {
                since: today.to_owned(),
                ..Self::default()
            },
            Err(e) => return Err(e.into()),
        };
        if usage.date != today {
            usage.date = today.to_owned();
            usage.today = Counts::default();
        }
        Ok(usage)
    }
    fn update(path: &Path, today: &str, add: impl Fn(&mut Counts)) -> Result<()> {
        fs::create_dir_all(path.parent().unwrap())?;
        // Several --transcribe processes can finish at once.
        let lock = fs::File::create(path.with_extension("lock"))?;
        lock.lock()?;
        let mut usage = Self::read(path, today)?;
        add(&mut usage.today);
        add(&mut usage.total);
        let tmp = path.with_extension("tmp");
        fs::write(&tmp, serde_json::to_vec(&usage)?)?;
        fs::rename(tmp, path)?;
        Ok(())
    }
}

impl Mode {
    fn path(self) -> Result<PathBuf> {
        config(match self {
            Self::Dictation => "usage.json",
            Self::Transcribe => "usage-transcribe.json",
        })
    }
    fn load(self) -> Result<Usage> {
        Usage::read(&self.path()?, &date())
    }
    // Never lose a transcription because a local accounting write failed.
    fn record(self, add: impl Fn(&mut Counts)) {
        if let Err(err) = self.path().and_then(|p| Usage::update(&p, &date(), add)) {
            WRITE_FAILED.store(true, Ordering::Relaxed);
            eprintln!("Could not save usage totals: {err}");
        }
    }
    pub fn speech(self, samples: usize) {
        self.record(|c| c.speech(samples))
    }
    pub fn cleanup(self, usage: &Value) {
        self.record(|c| c.cleanup(usage))
    }
}

struct Report {
    since: String,
    today: Counts,
    total: Counts,
    transcribe: Usage,
}

impl Report {
    fn load() -> Result<Self> {
        Ok(Self::new(Mode::Dictation.load()?, Mode::Transcribe.load()?))
    }
    fn new(dictation: Usage, transcribe: Usage) -> Self {
        Self {
            since: dictation.since.min(transcribe.since.clone()),
            today: dictation.today + transcribe.today,
            total: dictation.total + transcribe.total,
            transcribe,
        }
    }
}

pub fn summary() -> (String, String) {
    match Report::load() {
        Ok(u) if !WRITE_FAILED.load(Ordering::Relaxed) => (
            format!(
                "{}|{}|{}",
                u.today.row("Today"),
                u.total.row("All time"),
                u.transcribe.total.row("Transcribe")
            ),
            format!(
                "Today {} · All time {} USD (est.)",
                u.today.price(),
                u.total.price()
            ),
        ),
        _ => (
            "Usage unavailable!silabro --usage".into(),
            "Usage unavailable".into(),
        ),
    }
}

pub fn show() -> Result<()> {
    let text = match Report::load() {
        Ok(u) => {
            let note = if u.total.missing_usage > 0 || WRITE_FAILED.load(Ordering::Relaxed) {
                "\n* Some requests could not be counted."
            } else {
                ""
            };
            format!(
                "{}\n\n{}\n\n{}\n\n{}\n\n<small>Today and All time include Transcribe, used by other apps such as sttop.\nEstimated USD on this device since {}.\nWhisper bills at least 10 seconds per fragment.{note}</small>",
                u.today.details("Today"),
                u.total.details("All time"),
                u.transcribe.today.details("Transcribe today"),
                u.transcribe.total.details("Transcribe all time"),
                u.since
            )
        }
        Err(_) => {
            "Could not read the usage files. Your saved totals have not been overwritten.".into()
        }
    };
    Command::new("yad")
        .args([
            "--center",
            "--window-type=dialog",
            "--title=Silabro · Usage",
            "--borders=18",
            "--button=Close:0",
            &format!("--text={}", text.replace("<1s", "&lt;1s")),
        ])
        .status()?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;
    #[test]
    fn bills_each_fragment_and_discounts_only_cached_input() {
        let mut c = Counts::default();
        c.speech(16000);
        c.speech(192000);
        assert_eq!((c.audio_ms, c.billed_ms), (13000, 22000));
        assert!((c.speech_usd - 22. * 0.111 / 3600.).abs() < 1e-10);
        c.cleanup(&json!({"prompt_tokens":100,"completion_tokens":20,"prompt_tokens_details":{"cached_tokens":40}}));
        assert!((c.cleanup_usd - 0.0000406).abs() < 1e-10);
        c.cleanup(&Value::Null);
        assert!(c.price().ends_with('*'));
    }
    #[test]
    fn midnight_keeps_total_and_bad_data_is_preserved() {
        let p = std::env::temp_dir().join(format!("silabro-meter-{}.json", std::process::id()));
        Usage::update(&p, "2026-12-17", |c| c.speech(16000)).unwrap();
        Usage::update(&p, "2026-12-18", |c| c.speech(32000)).unwrap();
        let u = Usage::read(&p, "2026-12-18").unwrap();
        assert_eq!((u.today.audio_ms, u.total.audio_ms), (2000, 3000));
        assert_eq!(Usage::read(&p, "2026-12-19").unwrap().today.fragments, 0);
        fs::write(&p, "invalid").unwrap();
        assert!(Usage::update(&p, "2026-12-19", |c| c.speech(1)).is_err());
        assert_eq!(fs::read_to_string(&p).unwrap(), "invalid");
        fs::remove_file(p.with_extension("lock")).unwrap();
        fs::remove_file(p).unwrap();
    }
    #[test]
    fn totals_include_transcribe_and_also_show_it_alone() {
        let usage = |since: &str, samples| {
            let mut counts = Counts::default();
            counts.speech(samples);
            Usage {
                since: since.into(),
                today: counts,
                total: counts,
                ..Usage::default()
            }
        };
        let report = Report::new(usage("2026-12-18", 16000), usage("2026-12-23", 320000));
        assert_eq!(report.since, "2026-12-18");
        assert_eq!(
            (report.today.audio_ms, report.total.billed_ms),
            (21000, 30000)
        );
        assert_eq!(report.transcribe.total.audio_ms, 20000);
    }
}
