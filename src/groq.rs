use anyhow::{Context, Result, ensure};
use reqwest::{
    blocking::{
        Client,
        multipart::{Form, Part},
    },
    redirect::Policy,
};
use serde_json::{Value, json};
use std::{io::Cursor, time::Duration};

pub fn client() -> Result<Client> {
    Ok(Client::builder()
        .redirect(Policy::none())
        .timeout(Duration::from_secs(18))
        .build()?)
}

fn wav(samples: &[i16]) -> Result<Vec<u8>> {
    let mut out = Cursor::new(Vec::new());
    let mut writer = hound::WavWriter::new(
        &mut out,
        hound::WavSpec {
            channels: 1,
            sample_rate: 16000,
            bits_per_sample: 16,
            sample_format: hound::SampleFormat::Int,
        },
    )?;
    for &s in samples {
        writer.write_sample(s)?;
    }
    writer.finalize()?;
    Ok(out.into_inner())
}

pub fn transcribe(
    client: &Client,
    key: &str,
    samples: &[i16],
    language: Option<&str>,
) -> Result<String> {
    let form = Form::new().text("model", "whisper-large-v3").part(
        "file",
        Part::bytes(wav(samples)?)
            .file_name("speech.wav")
            .mime_str("audio/wav")?,
    );
    let form = match language {
        Some(code) => form.text("language", code.to_owned()),
        None => form,
    };
    let res = client
        .post("https://api.groq.com/openai/v1/audio/transcriptions")
        .bearer_auth(key)
        .multipart(form)
        .send()
        .context("Could not reach Groq")?;
    ensure!(
        res.status().as_u16() != 401,
        "Groq rejected the key. Open the Silabro tray menu → Groq API key."
    );
    ensure!(
        res.status().is_success(),
        "Groq returned HTTP {}",
        res.status().as_u16()
    );
    crate::usage::speech(samples.len());
    let data: Value = res.json()?;
    Ok(data["text"]
        .as_str()
        .context("Invalid transcription response")?
        .trim()
        .to_string())
}

pub fn clean(client: &Client, key: &str, text: &str, prompt: &str) -> Result<String> {
    if prompt.trim().is_empty() {
        return Ok(text.to_owned());
    }
    let data: Value = client
        .post("https://api.groq.com/openai/v1/chat/completions")
        .bearer_auth(key)
        .json(&json!({
            "model":"openai/gpt-oss-120b","reasoning_effort":"low","temperature":0,
            "messages":[{"role":"system","content":prompt},
            {"role":"user","content":text}]
        }))
        .send()?
        .error_for_status()?
        .json()?;
    crate::usage::cleanup(&data["usage"]);
    let s = data["choices"][0]["message"]["content"]
        .as_str()
        .unwrap_or("")
        .trim();
    ensure!(!s.is_empty() && s.len() <= 2 * text.len() + 12 && !s.contains("<think>"));
    Ok(s.to_string())
}

#[test]
fn wav_roundtrip() {
    let a = [-220, 0, 12345];
    let mut r = hound::WavReader::new(Cursor::new(wav(&a).unwrap())).unwrap();
    assert_eq!(r.spec().sample_rate, 16000);
    assert_eq!(
        r.samples::<i16>().collect::<Result<Vec<_>, _>>().unwrap(),
        a
    );
}

#[test]
fn blank_prompt_returns_transcription_without_authentication() {
    let client = Client::new();
    for prompt in ["", " \n\t"] {
        assert_eq!(clean(&client, "", "Hola.", prompt).unwrap(), "Hola.");
    }
}
