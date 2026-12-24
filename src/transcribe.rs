use crate::{groq::Groq, languages, prompt, rules, stored_key, usage::Mode};
use anyhow::{Context, Result, ensure};
use std::io::{Read, stdin};

/// `silabro --transcribe`: transcribes standard input for another program.
///
/// Reads 16 kHz mono signed 16-bit little-endian PCM until end of file and
/// prints the text with the saved language, prompt and rules. Empty input
/// only checks that the setup is complete. Never opens a dialog.
pub fn run() -> Result<()> {
    let key =
        stored_key()?.context("No Groq API key. Open the Silabro tray menu → Groq API key.")?;
    let language = languages::language()?;
    let prompt = prompt::load()?;
    let rules = prompt::load_rules()?;
    let mut bytes = Vec::new();
    stdin().read_to_end(&mut bytes)?;
    let pcm = samples(&bytes)?;
    if pcm.is_empty() {
        return Ok(());
    }
    let groq = Groq::new(key, Mode::Transcribe)?;
    let raw = groq.transcribe(&pcm, language)?;
    if raw.is_empty() {
        return Ok(());
    }
    println!("{}", rules::apply(&rules, groq.format(raw, &prompt))?);
    Ok(())
}

fn samples(bytes: &[u8]) -> Result<Vec<i16>> {
    ensure!(
        bytes.len().is_multiple_of(2),
        "Expected 16-bit PCM on standard input"
    );
    let (samples, _) = bytes.as_chunks();
    Ok(samples.iter().copied().map(i16::from_le_bytes).collect())
}

#[test]
fn reads_little_endian_samples() {
    assert_eq!(samples(&[1, 0, 0, 128]).unwrap(), [1, i16::MIN]);
    assert!(samples(&[1]).is_err());
}
