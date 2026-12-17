# Yappr

Push-to-talk voice typing for Linux with X11 and i3. Click the tray indicator to configure Yappr.

- **Set or replace Groq API key…** opens a masked dialog with a link to [Groq Console](https://console.groq.com/keys). Saving replaces the credential in the Linux keyring. Cancel leaves it unchanged. The first transcription checks the credential with Groq.
- **Change shortcut…** gives you 10 seconds to press a key or a modifier combination. Escape cancels. Choose a key you can dedicate to dictation. Firmware-only Fn keys cannot be detected by X11.
- **Start at login** controls the next i3 login. The microphone stays off until you hold the shortcut.
- **English**, **Spanish** or **Auto-detect** changes the language for the next recording. Preferences live in `~/.config/yappr` or under `XDG_CONFIG_HOME`.

Focus an editor and hold **Ctrl + Space** (the initial shortcut). Speak and release both keys. Yappr processes phrases while you speak and types the combined text after release. Keep focus in the same field until typing finishes.

Yappr records from the default PulseAudio or PipeWire source. A pause of about 600 ms or 12 seconds of continuous audio triggers an upload. Each segment goes to Groq Whisper Large V3, followed by GPT-OSS 120B cleanup. Failed cleanup falls back to the raw transcript. This is phrase-by-phrase dictation. [Groq bills a minimum of 10 seconds per audio request](https://console.groq.com/docs/speech-to-text). Short pauses can increase cost. Auto-detection can vary between phrases.

The tray shows a silver ring with a small satellite dot when idle, a green wave that responds to your voice while recording and a rotating violet arc while processing. A blue square means the shortcut picker is listening. Hover over a red ring for an error message. Yappr sends no desktop notifications.

## Privacy and limits

Capture stops on release, after two minutes, or on a detected X11 focus change. Previously sent audio cannot be recalled. Yappr writes no audio or transcript history and does not use the clipboard for typing. Groq receives audio and text. Configure [Zero Data Retention](https://console.groq.com/docs/your-data) separately. The destination app can save what you dictate.

X11 focus checks cannot distinguish two fields in the same window. Keep the cursor in place and avoid typing during insertion. Yappr flattens line breaks and never intentionally presses Enter. Review dictated commands in an editor first. The speech detector uses a fixed volume threshold and can miss quiet speech or pick up background sounds.

## Build and install

Requires Rust (edition 2024), OpenSSL development files, X11 with XTEST, parec, secret-tool with a working Secret Service, zenity and yad. On Arch the command-line tools are provided by libpulse, libsecret, zenity, xorg-xmodmap and yad.

    cargo build --locked --release
    install -Dm755 target/release/yappr ~/.local/bin/yappr

Add the contents of i3.conf once to your i3 config. Reload i3 and run `~/.local/bin/yappr --tray` once for the current session. Future logins start the icon automatically. The tray registers the shortcut directly with X11. Remove any i3 binding using the same keys.

## Checks

    cargo test --locked
    cargo clippy --all-targets -- -D warnings
    xvfb-run -a python test-x11.py

The virtual display test requires Tk and Xvfb. It types synthetic text into an isolated field and checks the result without audio or network access.
