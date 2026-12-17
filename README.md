# Yappr

Hold **Control + Space**, speak, then release to type into the focused editor. A small pill at the bottom of the screen shows **Recording** with a live input meter. It switches to **Transcribing** when you release the keys and disappears when the request finishes. No desktop notifications.

## Install

Supports macOS 13+ and Linux X11 with i3. Run the installer as your normal user.

```sh
installer=$(mktemp) && curl -fsSL https://raw.githubusercontent.com/v4rgas/yappr/main/install.sh -o "$installer" && bash "$installer"
```

You can also inspect [install.sh](install.sh) and run `bash install.sh` from a clone. Both methods install from the public main branch. Click the menu bar or tray icon, open **Groq API key…** and enter a fresh [Groq key](https://console.groq.com/keys). Never put a key in the installer. Dictation sends audio and text to Groq and may incur charges.

### Mac

The installer uses Apple's Command Line Tools, builds a native app in `~/Applications/Yappr.app`, checks its signature, runs an offline self-test and opens it. If prompted to install the developer tools, finish that step and rerun the command. No Homebrew or Rust required.

Allow **Microphone** and **Accessibility** for Yappr under **System Settings → Privacy & Security**. Press the shortcut again after granting access. If Control + Space already switches input sources, change that binding under **Keyboard → Keyboard Shortcuts → Input Sources**, or set another shortcut in Yappr. The build is signed locally and is not notarized. macOS may ask for access again after a rebuild. Set `YAPPR_SIGN_IDENTITY` to a local signing identity to use it instead of ad hoc signing.

### Linux

Install Rust 1.88+, a C toolchain, Git, pkg-config, Cairo, OpenSSL, libxkbcommon, X11 with XTEST, PulseAudio or PipeWire with Pulse support, a Secret Service keyring and the tray utilities. For example, on Arch Linux with i3:

```sh
sudo pacman -S --needed base-devel rust git curl cairo openssl libxkbcommon libpulse libsecret gnome-keyring zenity xorg-xmodmap yad
```

The installer builds `~/.local/bin/yappr`, adds the login entry once if your i3 config exists and starts the tray in the current X11 session. Yappr registers its shortcut directly. Remove any other i3 binding for the same keys.

### Updates

The managed install checks after launch and every six hours while running. Disable **Automatic updates** from the tray to opt out. Updates pull public `main` with `git pull --ff-only` into `~/.local/share/yappr/source`, build and check a replacement, then relaunch when dictation is idle. This trusts the code pushed to that branch. Your development checkout is separate. A failed build leaves the installed program in place. To retry manually, quit Yappr and rerun the installer.

## Menu

- **Formatting prompt…** edits the complete instructions sent with the next dictation. Save a blank prompt to use Whisper alone and skip the GPT-OSS request. **Restore default** loads the original for review. Save to apply or cancel to discard. Keep secrets out of the prompt.
- **Groq API key…** saves the key in the Linux keyring or macOS Keychain. Cancel leaves it unchanged. The first transcription checks the key with Groq.
- **Shortcut** accepts a key or key combination. Escape cancels. Choose a dedicated shortcut. Firmware-only Fn keys cannot be detected.
- **Start at login** controls future logins. The microphone stays off until you hold the shortcut.
- **English**, **Spanish** or **Auto-detect** changes the language for the next recording.

## Usage and privacy

**Today** and **All time** show local USD estimates. Click either row for details. The daily counter follows local midnight. All time counts requests since tracking started for this local profile, across all keys. Your plan, other devices, unobserved requests and custom pricing can change your actual bill.

Yappr uses [Whisper Large V3 at $0.111 per hour with a 10-second minimum per request](https://console.groq.com/docs/speech-to-text) and [GPT-OSS 120B at $0.33 per million input and $0.71 per million output tokens](https://console.groq.com/docs/model/openai/gpt-oss-120b). Reported [cached input costs half](https://console.groq.com/docs/prompt-caching). If cleanup fails, Yappr uses the transcription.

On Linux a pause of about 600 ms or 12 seconds of continuous speech triggers an upload. On Mac the audio is sent as one recording after release. Keep the same app and field focused until typing finishes. Capture stops on release, after two minutes or on a detected change of X11 window or Mac app. Previously sent audio cannot be recalled.

Yappr stores settings, custom instructions and aggregate usage in `~/.config/yappr` on Linux or app preferences on Mac. It writes no audio or transcript history and does not use the clipboard for typing. Configure [Zero Data Retention](https://console.groq.com/docs/your-data) separately. The destination app can save what you dictate. Yappr flattens line breaks and never intentionally presses Enter. Review commands in an editor before running them.

## Development

Linux:

```sh
cargo test --locked
cargo clippy --locked --all-targets -- -D warnings
xvfb-run -a python test-x11.py
cargo build --locked --release
target/release/yappr --tray
```

The virtual display test requires Tk and Xvfb. It types synthetic text into an isolated field without audio or network access.

Mac:

```sh
macos/build.sh "$(mktemp -d)/Yappr.app"
```

The Mac build verifies the bundle and runs checks for the bundled prompt, WAV generation and billing. Test permission prompts, audio and text insertion interactively on macOS.
