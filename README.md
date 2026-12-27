# RAMP — Rust Audiophile Music Player

> A native, high-performance Hi-Res desktop music player built with **Rust**, **egui/eframe**, and **rodio** — combining a **FiiO Music**-inspired audiophile interface, **Glassmorphism** design, real-time **10-Band Biquad DSP Equalizer**, **Poweramp**-style zoomable library views, **Spotify**-style synced lyrics, and a **Samsung One UI** animated wavy seek bar.

![Rust](https://img.shields.io/badge/Rust-Edition%202024-orange?logo=rust)
![UI](https://img.shields.io/badge/UI-egui%20%2F%20eframe%200.29-00b8f5)
![Audio](https://img.shields.io/badge/Audio-rodio%200.20%20%2B%20lofty%200.22-f0c258)
![DSP](https://img.shields.io/badge/DSP-10--Band%20Biquad%20EQ-1ac688)

---

## Features

### Hi-Res Audio Engine & Real-Time Metering
- **Multi-Format Playback**: Supports `FLAC`, `WAV`, `MP3`, and `OGG` via `rodio` with low-latency seeking and gap-friendly auto-next.
- **Automatic Audio Quality Classification**: Extracts technical metadata (`sample rate`, `bit depth`, `bitrate`, `channels`, `file size`) via `lofty` and badges tracks automatically:
  - **HI-RES**: Lossless (`FLAC` / `WAV`) at `> 44.1 kHz` or `≥ 24-bit`
  - **SQ (Lossless)**: CD-quality lossless (`16-bit / 44.1 kHz`)
  - **HQ**: Lossy audio at `≥ 256 kbps` or `≥ 48 kHz`
  - **STD**: Standard bitrate audio
- **120-Step Precision Volume Control**: Fine-grained audiophile step dial (`000–120`, supporting up to `150%` gain) with mouse-wheel scroll support and instant mute (`M`).
- **Real-Time PCM Telemetry**:
  - **Dual Analog VU Meter**: Vintage-warm illuminated L/R dials with responsive needle physics and live digital `CH-L` / `CH-R` dB readouts.
  - **16-Band Spectrum Analyzer**: Lock-free Goertzel spectral evaluation (`55 Hz – 14.5 kHz`) rendered as glowing rounded capsule bars with peak-hold indicators.

### FiiO-Style 10-Band DSP & Equalizer
- **ISO 10-Band Graphic Equalizer**: Real-time stereo **RBJ Peaking Biquad IIR** filters across `31 Hz`, `62 Hz`, `125 Hz`, `250 Hz`, `500 Hz`, `1 kHz`, `2 kHz`, `4 kHz`, `8 kHz`, and `16 kHz` (`-12.0 dB` to `+12.0 dB` per band).
- **Live Analytical Frequency Response Curve**: Computes and renders the exact mathematical magnitude response across `20 Hz – 20 kHz` in real time.
- **9 Built-In Audiophile Presets + Custom**: *Flat*, *Hi-Res Bass*, *Vocal*, *Acoustic*, *Jazz*, *Classical*, *Pop*, *Rock*, *Electronic*, plus auto-switched *Custom* mode.
- **Preamp, Transparent Soft-Limiter & Channel Balance**:
  - Preamp gain (`-12.0 dB` to `+12.0 dB`) paired with a transparent `tanh` soft-limiter (bit-accurate below `±0.92`, smoothly saturating peaks to prevent harsh digital clipping).
  - Independent **L/R Channel Balance** control (`Left 100% ↔ Center ↔ Right 100%`).
  - Lock-free revision-synced updates to the audio thread so the **VU Meter** and **Spectrum Visualizer** immediately reflect live EQ changes.
- **Precision Fader UX**: Drag or scroll (`±0.5 dB` steps), double-click any fader/Preamp/Balance to snap back to `0.0 dB` / Center, and toggle instant A/B bypass (`E`).

### 4-Mode Now Playing Studio Stage
- **Cover Mode (`1`)**: Responsive *Studio Split* layout on wide windows (automatically stacks vertically on smaller windows), featuring:
  - Large album artwork with dominant-color reactive ambient aura, layered shadows, specular glass highlight, smooth dual-slot cross-fade, and hover Play/Pause overlay.
  - Clickable **Artist** and **Album** links to jump directly into their library pages.
  - Quick Action pills (*Favorite*, *+ Playlist*, *EQ*, *Queue*, *Lyrics*).
  - 4-Card **Audio Signal Chain Bento** (*Format*, *Resolution*, *Bitrate*, *Channels & Size*).
  - **Live Mini-Lyrics Card** (when synced lyrics are available) and an interactive **Up Next** preview card.
- **Vinyl Mode (`2`)**: Rotating vinyl turntable deck with cross-fading center label, click-to-play/pause disc, and smooth interpolated tonearm animation.
- **VU Meter Mode (`3`)**: Full studio Dual Analog VU rack with ambient lighting and live dB telemetry.
- **Lyrics & Audio Inspector Mode (`4`)**:
  - **Spotify-Style Synced Lyrics**: Reads sidecar `.lrc` files and embedded audio lyrics tags with smooth 60 FPS gliding scroll, animated intro dots before the first vocal line, and **click-to-seek** on any synced lyric line.
  - Full audio properties and file path inspector.

### Compact Mini Player Mode
- Toggle instantly via the transport bar icon or **`Ctrl + M`**.
- Resizes cleanly into a sleek floating Glassmorphism card (`452 × 182`) with:
  - **Always-on-Top (`PIN`)** toggle (persisted in `config.json`).
  - Cross-fading album art (click to Play/Pause, double-click to restore full window).
  - Quality badge, animated mini EQ bars, quick **EQ ON/OFF** toggle, **One UI wavy seek bar**, full transport controls, favorite button, and compact volume slider.
- Restores your exact previous window dimensions when returning to full mode.

### Glassmorphism UI & Visual Craft
- **Dark & Light Themes**: Full dual-palette Glassmorphism system toggleable anytime with **`T`**.
- **4 Accent Themes**: *Electric Cyan*, *Amber Gold*, *Emerald*, and *Studio Red*.
- **Dual-Slot Cross-Fade Ambient Backdrop**: Background-decoded blurred cover art transitions seamlessly between tracks with dominant-color glow.
- **Samsung One UI Wavy Seek Bar**: Smooth sine-wave animated progress bar while playing that gracefully flattens when paused.
- **Multilingual Font Fallback**: Automatic Windows system font loading for CJK / Japanese titles, artists, and lyrics.

### Poweramp-Style Zoomable Library & Portable Playlists
- **6-Level Zoomable Virtualized Views**: Seamlessly switch between *Multi-Column*, *Compact List*, *Detail List*, *Cover List*, *Small Grid*, and *Large Grid* using **`Ctrl + Scroll`**, **`Ctrl + +` / `Ctrl + -`**, or the zoom pill control.
- **Async Background Scanning & Drag-and-Drop**: Add multiple music folders or drag and drop folders, individual audio files, or playlists directly onto the window without freezing the UI, backed by an asynchronous square thumbnail cache.
- **Rich Navigation & 8-Mode Sorting**: Browse by *All Tracks*, *Playlists*, *Favorites*, *Recently Played*, *Folders*, *Artists*, *Albums*, and *Genres*; real-time instant search (`Ctrl + F`); sort ascending/descending by *Title*, *Artist*, *Artist–Album*, *Album*, *Recently Added*, *Duration*, *Audio Quality*, or *Filename* with collapsible group headers.
- **Portable Playlist Import/Export**:
  - Create, rename, reorder, and manage custom playlists.
  - Import and export `.m3u8`, `.m3u`, and portable `.ramp.json` files.
  - **6-Tier Auto-Healing Track Matcher**: Automatically resolves tracks even when playlists are moved across folders, drives, or devices (e.g., Windows ↔ Android / Poweramp).

---

## Keyboard Shortcuts

| Shortcut | Action |
| :--- | :--- |
| `Space` | Play / Pause |
| `Left` / `Right` | Seek backward / forward 5 seconds |
| `Shift + Left` / `Ctrl + Left` | Previous track |
| `Shift + Right` / `Ctrl + Right` | Next track |
| `Up` / `Down` | Volume up / down (`±2` steps) |
| `M` | Mute / Unmute |
| `E` | Open/Close **FiiO 10-Band EQ** (toggles EQ ON/OFF in Mini Player) |
| `Ctrl + M` | Toggle **Compact Mini Player Mode** |
| `Q` | Toggle **Play Queue** drawer |
| `F` | Toggle **Favorite** on current track |
| `T` | Switch **Dark / Light** theme mode |
| `Ctrl + F` | Focus library search bar |
| `Ctrl + Scroll` / `Ctrl + +` / `Ctrl + -` | Zoom library view density (6 Poweramp-style levels) |
| `1` / `2` / `3` / `4` | Switch Now Playing mode (*Cover / Vinyl / VU Meter / Lyrics*) |
| `Esc` | Close active modal (e.g., Equalizer window) |

---

## Project Architecture

```text
RAMP/
├── Cargo.toml           # Crate manifest (package name: "ramp", Rust Edition 2024)
├── src/
│   ├── main.rs          # Application entry point, native viewport & font initialization
│   ├── app.rs           # Core RampApp state, transport, Now Playing, EQ modal & Mini Player
│   ├── audio.rs         # Real-time PCM MeterSource (Goertzel 16-band spectrum, L/R RMS & peak)
│   ├── dsp.rs           # Real-time 10-band RBJ Biquad EQ, Preamp, tanh soft-limiter & Balance
│   ├── library.rs       # Async folder scanner, lofty metadata/art decoder & Thumbnail cache
│   ├── library_views.rs # Virtualized 6-level zoomable Poweramp-style track & category views
│   ├── lyrics.rs        # .lrc sidecar & embedded lyrics parser + timestamp syncing
│   ├── models.rs        # Track, Config, QualityTier, ListViewMode & shared data types
│   ├── playlist.rs      # User playlists, .m3u8/.m3u/.ramp.json I/O & 6-tier track matcher
│   ├── theme.rs         # Dark/Light Glassmorphism palettes, 4 accent themes & CJK font loader
│   └── widgets.rs       # Custom egui widgets (One UI seek bar, VU meters, EQ curve/faders, Vinyl)
└── .gitignore           # Excludes /target, config.json, and config.txt
```

### Core Dependencies
- [`eframe`](https://crates.io/crates/eframe) `0.29` — Immediate-mode GUI framework (`egui` + native desktop backend)
- [`rodio`](https://crates.io/crates/rodio) `0.20` — Cross-platform audio decoding & playback
- [`lofty`](https://crates.io/crates/lofty) `0.22` — Audio metadata, technical properties & embedded cover art/lyrics extraction
- [`image`](https://crates.io/crates/image) `0.25` — Cover art resizing, Gaussian blur backdrop & dominant color extraction
- [`rfd`](https://crates.io/crates/rfd) `0.18` — Native OS folder and file pickers
- [`walkdir`](https://crates.io/crates/walkdir) `3.1` — Fast recursive directory traversal
- [`serde`](https://crates.io/crates/serde) & [`serde_json`](https://crates.io/crates/serde_json) `1.0` — Persistent configuration & portable JSON playlists
- [`fastrand`](https://crates.io/crates/fastrand) `2.5` — Lightweight shuffle randomization

---

## Getting Started

### Prerequisites
- **Rust toolchain** (supports Rust Edition 2024; install via [rustup.rs](https://rustup.rs))
- An active audio output device (Windows WASAPI, Linux ALSA, or macOS CoreAudio via `rodio`/`cpal`)

### Clone & Run
```bash
git clone https://github.com/ElCarr16/RAMP.git
cd RAMP

# Run in release mode (recommended for smooth 60 FPS animations and zero-latency DSP)
cargo run --release
```

### Run Unit Tests
```bash
cargo test
```

### Build Windows Installer (`RAMP-Setup.exe`)
1. Build the optimized Windows GUI binary:
   ```powershell
   cargo build --release
   ```
2. Compile the Inno Setup 6 installer script:
   ```powershell
   & "$env:LOCALAPPDATA\Programs\Inno Setup 6\ISCC.exe" "installer\RAMP.iss"
   ```
   The Windows Setup Wizard will be generated at `installer/output/RAMP-Setup-0.1.1.exe` (includes Start Menu & optional Desktop shortcuts, custom RAMP icon, and clean Windows uninstaller).

---

## Configuration & Persistence

When installed on Windows, RAMP automatically stores your settings in `%APPDATA%\RAMP\config.json` (or in a local `config.json` when running in development via `cargo run`):
- Library folders
- Volume level, Shuffle & Repeat modes
- Active Dark/Light mode, Accent theme, Now Playing view mode, and Library zoom level
- Sort order and direction
- Favorites, Recently Played history, and User Playlists
- **10-Band EQ / DSP** state (enabled flag, preset, 10 band gains, Preamp gain, L/R Channel Balance)
- **Mini Player** Always-on-Top preference

---

## Contributing

Contributions, bug reports, and feature suggestions are welcome! Feel free to open an issue or submit a pull request.
