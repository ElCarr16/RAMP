use crate::dsp::DspConfig;
use crate::i18n::{AppLanguage, tr};
use crate::playlist::UserPlaylist;
use crate::theme::{AccentTheme, ThemeMode};
use serde::{Deserialize, Serialize};
use std::collections::{HashMap, HashSet};
use std::path::PathBuf;
use std::time::Duration;

pub const CONFIG_FILE: &str = "config.json";
pub const LIBRARY_CACHE_FILE: &str = "library_cache.json";
pub const MAX_VOLUME_STEPS: u8 = 120;

/// Resolusi path `config.json` untuk aplikasi Windows terinstal:
/// - Saat development (`cargo run` di folder proyek yang sudah punya `config.json`), gunakan file lokal.
/// - Saat dijalankan sebagai aplikasi terinstal (mis. di `Program Files\RAMP`), simpan ke `%APPDATA%\RAMP\config.json`
///   agar selalu bisa ditulis tanpa hak Administrator.
pub fn config_file_path() -> PathBuf {
    let cwd_cfg = PathBuf::from(CONFIG_FILE);
    if cwd_cfg.exists() {
        return cwd_cfg;
    }
    #[cfg(target_os = "windows")]
    if let Ok(appdata) = std::env::var("APPDATA") {
        if !appdata.trim().is_empty() {
            return PathBuf::from(appdata).join("RAMP").join(CONFIG_FILE);
        }
    }
    #[cfg(not(target_os = "windows"))]
    if let Ok(home) = std::env::var("HOME") {
        if !home.trim().is_empty() {
            return PathBuf::from(home)
                .join(".config")
                .join("ramp")
                .join(CONFIG_FILE);
        }
    }
    cwd_cfg
}

/// Lokasi file cache pustaka (`library_cache.json`) berdampingan dengan `config.json`
pub fn library_cache_path() -> PathBuf {
    let cfg = config_file_path();
    cfg.parent()
        .filter(|p| !p.as_os_str().is_empty())
        .map(|p| p.join(LIBRARY_CACHE_FILE))
        .unwrap_or_else(|| PathBuf::from(LIBRARY_CACHE_FILE))
}

/// Direktori cache terjemahan lirik (`lyrics_cache`) berdampingan dengan `config.json`
pub fn lyrics_cache_dir() -> PathBuf {
    let cfg = config_file_path();
    cfg.parent()
        .filter(|p| !p.as_os_str().is_empty())
        .map(|p| p.join("lyrics_cache"))
        .unwrap_or_else(|| PathBuf::from("lyrics_cache"))
}

#[derive(PartialEq, Eq, Clone, Copy, Serialize, Deserialize, Debug)]
pub enum LyricsDisplayMode {
    DualLine,
    Replace,
}

impl Default for LyricsDisplayMode {
    fn default() -> Self {
        Self::DualLine
    }
}

#[derive(PartialEq, Eq, Clone, Copy, Serialize, Deserialize, Debug)]
pub enum LyricsTranslateLang {
    Auto,
    Indonesian,
    English,
}

impl Default for LyricsTranslateLang {
    fn default() -> Self {
        Self::Auto
    }
}

impl LyricsTranslateLang {
    pub fn resolve_code(&self, app_lang: AppLanguage) -> &'static str {
        match self {
            LyricsTranslateLang::Auto => match app_lang {
                AppLanguage::Indonesian => "id",
                AppLanguage::English => "en",
            },
            LyricsTranslateLang::Indonesian => "id",
            LyricsTranslateLang::English => "en",
        }
    }

    pub fn label(&self, app_lang: AppLanguage) -> &'static str {
        match self {
            LyricsTranslateLang::Auto => tr(app_lang, "Otomatis (Ikut Bahasa App)", "Auto (Follow App Language)"),
            LyricsTranslateLang::Indonesian => "Indonesia (ID)",
            LyricsTranslateLang::English => "English (EN)",
        }
    }
}

#[derive(PartialEq, Eq, Clone, Copy, Serialize, Deserialize, Debug)]
pub enum RepeatMode {
    Off,
    All,
    One,
}

impl Default for RepeatMode {
    fn default() -> Self {
        Self::Off
    }
}

#[derive(PartialEq, Eq, Clone, Copy, Debug)]
pub enum NavTab {
    NowPlaying,
    SemuaLagu,
    Playlist,
    Favorit,
    Riwayat,
    Folder,
    Artis,
    Album,
    Genre,
    Statistik,
    Pengaturan,
}

#[derive(PartialEq, Eq, Clone, Copy, Serialize, Deserialize, Debug)]
pub enum NowPlayingMode {
    Cover,
    Vinyl,
    VuMeter,
    Spectrum,
    Lyrics,
}

impl Default for NowPlayingMode {
    fn default() -> Self {
        Self::Cover
    }
}

impl NowPlayingMode {
    pub fn label_lang(&self, lang: AppLanguage) -> &'static str {
        match self {
            NowPlayingMode::Cover => "Cover",
            NowPlayingMode::Vinyl => "Vinyl",
            NowPlayingMode::VuMeter => "VU Meter",
            NowPlayingMode::Spectrum => "Spectrum",
            NowPlayingMode::Lyrics => tr(lang, "Lirik & Info", "Lyrics & Info"),
        }
    }

    pub const ALL: [NowPlayingMode; 5] = [
        NowPlayingMode::Cover,
        NowPlayingMode::Vinyl,
        NowPlayingMode::VuMeter,
        NowPlayingMode::Spectrum,
        NowPlayingMode::Lyrics,
    ];
}

#[derive(PartialEq, Eq, Clone, Copy, Serialize, Deserialize, Debug)]
pub enum SortBy {
    Judul,
    Artis,
    ArtisAlbum,
    Album,
    BaruDitambahkan,
    Durasi,
    Kualitas,
    NamaFile,
}

impl Default for SortBy {
    fn default() -> Self {
        Self::ArtisAlbum
    }
}

impl SortBy {
    pub fn label_lang(&self, lang: AppLanguage) -> &'static str {
        match self {
            SortBy::Judul => tr(lang, "Judul", "Title"),
            SortBy::Artis => tr(lang, "Artis", "Artist"),
            SortBy::ArtisAlbum => tr(lang, "Artis - Album", "Artist - Album"),
            SortBy::Album => tr(lang, "Album", "Album"),
            SortBy::BaruDitambahkan => tr(lang, "Baru Ditambahkan", "Recently Added"),
            SortBy::Durasi => tr(lang, "Durasi", "Duration"),
            SortBy::Kualitas => tr(lang, "Kualitas Audio", "Audio Quality"),
            SortBy::NamaFile => tr(lang, "Nama File", "File Name"),
        }
    }

    pub const ALL: [SortBy; 8] = [
        SortBy::Judul,
        SortBy::Artis,
        SortBy::ArtisAlbum,
        SortBy::Album,
        SortBy::BaruDitambahkan,
        SortBy::Durasi,
        SortBy::Kualitas,
        SortBy::NamaFile,
    ];
}

/// Mode pengurutan daftar Playlist Saya
#[derive(PartialEq, Eq, Clone, Copy, Serialize, Deserialize, Debug)]
pub enum PlaylistSortBy {
    Custom,
    Name,
    CreatedAt,
    TrackCount,
}

impl Default for PlaylistSortBy {
    fn default() -> Self {
        Self::Custom
    }
}

impl PlaylistSortBy {
    pub const ALL: [PlaylistSortBy; 4] = [
        PlaylistSortBy::Custom,
        PlaylistSortBy::Name,
        PlaylistSortBy::CreatedAt,
        PlaylistSortBy::TrackCount,
    ];

    pub fn label_lang(&self, lang: AppLanguage) -> &'static str {
        match self {
            PlaylistSortBy::Custom => tr(lang, "Urutan Kustom", "Custom Order"),
            PlaylistSortBy::Name => tr(lang, "Nama (A–Z)", "Name (A–Z)"),
            PlaylistSortBy::CreatedAt => tr(lang, "Baru Dibuat", "Recently Created"),
            PlaylistSortBy::TrackCount => tr(lang, "Jumlah Lagu", "Track Count"),
        }
    }
}

#[derive(PartialEq, Eq, PartialOrd, Ord, Clone, Copy, Serialize, Deserialize, Debug)]
pub enum QualityTier {
    Standard = 0,
    HighQuality = 1,
    Lossless = 2,
    HiRes = 3,
}

/// 6 tingkat kepadatan tampilan pustaka (zoomable via tombol atau Ctrl+Scroll)
#[derive(PartialEq, Eq, Clone, Copy, Serialize, Deserialize, Debug)]
pub enum ListViewMode {
    CompactColumns, // 0: Daftar 2-3 kolom padat
    CompactList,    // 1: Daftar 1 baris ringkas
    DetailList,     // 2: Daftar detail 2 baris + grup
    CoverList,      // 3: Daftar dengan thumbnail cover 56x56
    SmallGrid,      // 4: Grid cover kecil (padat)
    LargeGrid,      // 5: Grid cover besar
}

impl Default for ListViewMode {
    fn default() -> Self {
        Self::DetailList
    }
}

impl ListViewMode {
    pub const ALL: [ListViewMode; 6] = [
        ListViewMode::CompactColumns,
        ListViewMode::CompactList,
        ListViewMode::DetailList,
        ListViewMode::CoverList,
        ListViewMode::SmallGrid,
        ListViewMode::LargeGrid,
    ];

    pub fn index(&self) -> usize {
        match self {
            ListViewMode::CompactColumns => 0,
            ListViewMode::CompactList => 1,
            ListViewMode::DetailList => 2,
            ListViewMode::CoverList => 3,
            ListViewMode::SmallGrid => 4,
            ListViewMode::LargeGrid => 5,
        }
    }

    pub fn from_index(idx: usize) -> Self {
        Self::ALL[idx.min(Self::ALL.len() - 1)]
    }

    pub fn zoom_in(&self) -> Self {
        Self::from_index((self.index() + 1).min(Self::ALL.len() - 1))
    }

    pub fn zoom_out(&self) -> Self {
        Self::from_index(self.index().saturating_sub(1))
    }

    pub fn label_lang(&self, lang: AppLanguage) -> &'static str {
        match self {
            ListViewMode::CompactColumns => tr(lang, "Multi-Kolom", "Multi-Column"),
            ListViewMode::CompactList => tr(lang, "Ringkas", "Compact"),
            ListViewMode::DetailList => tr(lang, "Detail", "Detail"),
            ListViewMode::CoverList => tr(lang, "List Cover", "Cover List"),
            ListViewMode::SmallGrid => tr(lang, "Grid Kecil", "Small Grid"),
            ListViewMode::LargeGrid => tr(lang, "Grid Besar", "Large Grid"),
        }
    }
}

#[derive(Serialize, Deserialize)]
#[serde(default)]
pub struct Config {
    pub daftar_folder: Vec<PathBuf>,
    pub volume: f32,
    pub shuffle: bool,
    pub repeat: RepeatMode,
    pub sort_by: SortBy,
    pub sort_asc: bool,
    pub accent: AccentTheme,
    pub theme_mode: ThemeMode,
    pub now_playing_mode: NowPlayingMode,
    pub list_view_mode: ListViewMode,
    pub favorites: HashSet<PathBuf>,
    pub recently_played: Vec<PathBuf>,
    pub user_playlists: Vec<UserPlaylist>,
    pub playlist_sort_by: PlaylistSortBy,
    pub playlist_sort_asc: bool,
    pub playback_speed: f32,
    pub play_counts: HashMap<PathBuf, u32>,
    pub total_listening_secs: u64,
    pub dsp: DspConfig,
    pub mini_always_on_top: bool,
    pub audio_output_device: Option<String>,
    pub enable_bg_blur: bool,
    pub enable_seek_wave: bool,
    pub micro_fade_in: bool,
    pub language: AppLanguage,
    pub last_played_path: Option<PathBuf>,
    pub last_played_pos_secs: f32,
    pub ui_scale: f32,
    pub auto_watch_folders: bool,
    pub listenbrainz_enabled: bool,
    pub listenbrainz_token: String,
    #[serde(default)]
    pub lyrics_offsets: HashMap<PathBuf, f32>,
    #[serde(default)]
    pub lyrics_display_mode: LyricsDisplayMode,
    #[serde(default)]
    pub lyrics_translate_lang: LyricsTranslateLang,
    #[serde(default)]
    pub lyrics_romaji_default: bool,
}

impl Default for Config {
    fn default() -> Self {
        Self {
            daftar_folder: Vec::new(),
            volume: 0.85,
            shuffle: false,
            repeat: RepeatMode::Off,
            sort_by: SortBy::ArtisAlbum,
            sort_asc: true,
            accent: AccentTheme::Cyan,
            theme_mode: ThemeMode::Dark,
            now_playing_mode: NowPlayingMode::Cover,
            list_view_mode: ListViewMode::DetailList,
            favorites: HashSet::new(),
            recently_played: Vec::new(),
            user_playlists: Vec::new(),
            playlist_sort_by: PlaylistSortBy::Custom,
            playlist_sort_asc: true,
            playback_speed: 1.0,
            play_counts: HashMap::new(),
            total_listening_secs: 0,
            dsp: DspConfig::default(),
            mini_always_on_top: true,
            audio_output_device: None,
            enable_bg_blur: true,
            enable_seek_wave: true,
            micro_fade_in: true,
            language: AppLanguage::Indonesian,
            last_played_path: None,
            last_played_pos_secs: 0.0,
            ui_scale: 1.0,
            auto_watch_folders: true,
            listenbrainz_enabled: false,
            listenbrainz_token: String::new(),
            lyrics_offsets: HashMap::new(),
            lyrics_display_mode: LyricsDisplayMode::DualLine,
            lyrics_translate_lang: LyricsTranslateLang::Auto,
            lyrics_romaji_default: false,
        }
    }
}

#[derive(Clone, Serialize, Deserialize)]
pub struct Track {
    pub path: PathBuf,
    pub nama_file: String,
    pub format_audio: String,
    pub folder_induk: String,
    pub judul: String,
    pub artis: String,
    pub album: String,
    pub genre: String,
    pub tahun: Option<u32>,
    pub track_number: Option<u32>,
    pub durasi: Duration,
    // Audiophile technical telemetry
    pub sample_rate: Option<u32>,
    pub bit_depth: Option<u8>,
    pub bitrate: Option<u32>,
    pub channels: Option<u8>,
    pub file_size: u64,
    pub date_added: u64,
    pub quality: QualityTier,
    #[serde(default)]
    pub rg_track_gain: Option<f32>,
    #[serde(default)]
    pub rg_album_gain: Option<f32>,
    #[serde(default)]
    pub rg_track_peak: Option<f32>,
    // Pre-computed lowercase keys untuk performa sortir & pencarian instan
    pub search_key: String,
    pub judul_low: String,
    pub artis_low: String,
    pub album_low: String,
    pub nama_file_low: String,
    pub durasi_str: String,
    pub tech_spec_short: String,
}

impl Track {
    pub fn tech_spec_full(&self) -> String {
        let mut parts = vec![self.format_audio.clone()];
        if let Some(bd) = self.bit_depth {
            if let Some(sr) = self.sample_rate {
                parts.push(format!("{}-bit / {:.1} kHz", bd, sr as f32 / 1000.0));
            } else {
                parts.push(format!("{}-bit", bd));
            }
        } else if let Some(sr) = self.sample_rate {
            parts.push(format!("{:.1} kHz", sr as f32 / 1000.0));
        }

        if let Some(br) = self.bitrate {
            if br > 0 {
                parts.push(format!("{} kbps", br));
            }
        }

        if let Some(ch) = self.channels {
            parts.push(match ch {
                1 => "Mono".to_string(),
                2 => "Stereo".to_string(),
                n => format!("{} ch", n),
            });
        }

        parts.join("  •  ")
    }

    /// Hitung kompensasi ReplayGain (dB) sesuai mode (Off/Track/Album) dengan anti-clipping peak
    pub fn effective_replay_gain_db(&self, mode: crate::dsp::ReplayGainMode) -> f32 {
        let raw_db = match mode {
            crate::dsp::ReplayGainMode::Off => return 0.0,
            crate::dsp::ReplayGainMode::Track => self.rg_track_gain.or(self.rg_album_gain),
            crate::dsp::ReplayGainMode::Album => self.rg_album_gain.or(self.rg_track_gain),
        }
        .unwrap_or(0.0);

        if let Some(peak) = self.rg_track_peak {
            if peak > 0.001 {
                let max_safe_db = -20.0 * peak.log10();
                return raw_db.min(max_safe_db).clamp(-18.0, 12.0);
            }
        }
        raw_db.clamp(-18.0, 12.0)
    }

    pub fn file_size_str(&self) -> String {
        let kb = self.file_size as f64 / 1024.0;
        if kb >= 1024.0 {
            format!("{:.2} MB", kb / 1024.0)
        } else {
            format!("{:.0} KB", kb)
        }
    }
}

pub fn format_durasi(d: Duration) -> String {
    let total_detik = d.as_secs();
    let jam = total_detik / 3600;
    let menit = (total_detik % 3600) / 60;
    let detik = total_detik % 60;
    if jam > 0 {
        format!("{}:{:02}:{:02}", jam, menit, detik)
    } else {
        format!("{}:{:02}", menit, detik)
    }
}

pub fn volume_to_steps(volume: f32) -> u8 {
    ((volume.clamp(0.0, 1.5) / 1.5) * MAX_VOLUME_STEPS as f32).round() as u8
}

pub fn steps_to_volume(steps: u8) -> f32 {
    (steps.min(MAX_VOLUME_STEPS) as f32 / MAX_VOLUME_STEPS as f32) * 1.5
}

/// Baris datar tervirtualisasi untuk daftar lagu (bisa header grup atau baris lagu)
#[derive(Clone)]
pub enum DisplayRow {
    ArtistHeader {
        key: String,
        label: String,
        count: usize,
        collapsed: bool,
    },
    AlbumHeader {
        key: String,
        label: String,
        count: usize,
        indent: f32,
        collapsed: bool,
    },
    TrackRow {
        track_idx: usize,
        number_str: String,
        show_artist: bool,
        indent: f32,
    },
}

/// Kartu untuk tampilan grid Folder / Artis / Album / Genre
#[derive(Clone)]
pub struct GroupCard {
    pub name: String,
    pub subtitle: String,
    pub hi_res_count: usize,
    pub sample_track_path: PathBuf,
}
