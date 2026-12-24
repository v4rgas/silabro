# Silabro

Hold **Control + Space** to dictate. Release to type into the focused field. Keep it focused until typing finishes.

## Install

**macOS 13+** or **Linux with i3 on X11**. On Linux, install the [dependencies](#linux-dependencies) first.

```sh
installer=$(mktemp) && curl -fsSL https://raw.githubusercontent.com/v4rgas/silabro/main/install.sh -o "$installer" && bash "$installer"
```

1. On macOS, allow **Microphone** and **Accessibility** under **System Settings → Privacy & Security**.
2. Open **Groq API key…** in the menu bar or tray and enter your [Groq key](https://console.groq.com/keys).
3. If Control + Space is taken, change **Shortcut** in the same menu.

The [installer](install.sh) builds from `main`. Choose **Check for updates now** in the menu (or run `silabro --update` on Linux) to install the latest changes even when **Automatic updates** is off. Silabro restarts after the current dictation finishes.

### Linux dependencies

Requires Rust 1.89+, PulseAudio or PipeWire with Pulse support, and a Secret Service keyring. On Arch Linux with i3, run

```sh
sudo pacman -S --needed base-devel rust git curl cairo openssl libxkbcommon libpulse libsecret gnome-keyring zenity xorg-xmodmap yad
```

## Dictation and privacy

Silabro sends audio to Groq for Whisper transcription. Choose **Dictation language…** and select one language to set it explicitly. With zero or multiple languages selected, Whisper detects the language automatically. Linux sends chunks as you speak. macOS sends the recording on release.

By default, GPT-OSS formats the transcript. **Save an empty Formatting prompt… to use Whisper alone.** Groq may charge for requests. The menu shows estimated costs.

Silabro stores your key in Keychain or the Linux keyring and keeps no audio or transcript history. [Groq retention settings](https://console.groq.com/docs/your-data) apply separately.

## Output rules

Paste a JSON array into **Output rules…** in the tray or menu bar (`silabro --rules` on Linux). Leave it blank to disable rules.

```json
[
  "lowercase",
  {"pattern": "[¿?]", "replace": ""},
  {"pattern": "ticket (\\d+)", "replace": "#$1"}
]
```

This turns “¿Revisaste el ticket 42?” into “revisaste el #42”. Rules run locally in order after formatting, even if the prompt is blank or formatting fails.

To generate rules with a model, copy this prompt and add your request.

> Return only a JSON array. Each item is either "lowercase" or an object with "pattern" and "replace" strings. Replace all regex matches. Use numbered captures like $1. Escape backslashes for JSON. Use regex syntax shared by Rust regex and ICU. Avoid lookaround and pattern backreferences.

## Use from other programs

`silabro --transcribe` reads 16 kHz mono 16-bit PCM from standard input and prints the text. It uses your saved key, language, prompt, and rules. On macOS, run `~/Applications/Silabro.app/Contents/MacOS/Silabro --transcribe`.

```sh
ffmpeg -v error -i note.m4a -ac 1 -ar 16000 -f s16le - | silabro --transcribe
```

[sttop](https://github.com/v4rgas/sttop) uses it to transcribe meetings with `sttop --backend silabro`. The menu shows this cost under **Transcribe**. **Today** and **All time** include it.

## Development

### Linux

```sh
cargo test --locked
cargo clippy --locked --all-targets -- -D warnings
xvfb-run -a python test-x11.py
cargo build --locked --release
target/release/silabro --tray
```

The X11 test requires Tk and Xvfb.

### macOS

```sh
macos/build.sh "$(mktemp -d)/Silabro.app"
```
