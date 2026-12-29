use crate::i18n::{AppLanguage, tr};
use serde::{Deserialize, Serialize};
use std::f32::consts::TAU;
use std::sync::atomic::{AtomicU32, AtomicU64, Ordering};
use std::sync::{Arc, Mutex};

pub const EQ_BANDS: usize = 10;

/// Frekuensi tengah ISO 10-band standar RAMP Audio Engine
pub const EQ_FREQS: [f32; EQ_BANDS] = [
    31.0, 62.0, 125.0, 250.0, 500.0, 1000.0, 2000.0, 4000.0, 8000.0, 16000.0,
];

pub const EQ_LABELS: [&str; EQ_BANDS] = [
    "31", "62", "125", "250", "500", "1K", "2K", "4K", "8K", "16K",
];

pub const EQ_MIN_DB: f32 = -12.0;
pub const EQ_MAX_DB: f32 = 12.0;
const EQ_Q: f32 = 1.414;

#[derive(PartialEq, Eq, Clone, Copy, Serialize, Deserialize, Debug)]
pub enum EqPreset {
    Flat,
    HiResBass,
    Vocal,
    Acoustic,
    Jazz,
    Classical,
    Pop,
    Rock,
    Electronic,
    Custom,
}

impl Default for EqPreset {
    fn default() -> Self {
        Self::Flat
    }
}

impl EqPreset {
    pub const SELECTABLE: [EqPreset; 9] = [
        EqPreset::Flat,
        EqPreset::HiResBass,
        EqPreset::Vocal,
        EqPreset::Acoustic,
        EqPreset::Jazz,
        EqPreset::Classical,
        EqPreset::Pop,
        EqPreset::Rock,
        EqPreset::Electronic,
    ];

    pub fn label(&self) -> &'static str {
        match self {
            EqPreset::Flat => "Flat",
            EqPreset::HiResBass => "Hi-Res Bass",
            EqPreset::Vocal => "Vokal",
            EqPreset::Acoustic => "Akustik",
            EqPreset::Jazz => "Jazz",
            EqPreset::Classical => "Klasik",
            EqPreset::Pop => "Pop",
            EqPreset::Rock => "Rock",
            EqPreset::Electronic => "Elektronik",
            EqPreset::Custom => "Kustom",
        }
    }

    pub fn gains(&self) -> [f32; EQ_BANDS] {
        match self {
            EqPreset::Flat => [0.0; EQ_BANDS],
            EqPreset::HiResBass => [5.5, 4.5, 2.5, 0.5, 0.0, 0.0, 1.0, 2.0, 2.5, 2.0],
            EqPreset::Vocal => [-1.5, -1.0, 0.0, 2.0, 3.5, 4.0, 3.0, 1.5, 0.5, 0.0],
            EqPreset::Acoustic => [2.0, 1.5, 1.0, 0.5, 1.5, 2.0, 2.5, 2.0, 1.5, 1.0],
            EqPreset::Jazz => [2.5, 1.5, 1.0, 2.0, -1.0, -1.0, 0.5, 1.5, 2.5, 3.0],
            EqPreset::Classical => [3.0, 2.0, 1.0, 0.0, 0.0, 0.0, 1.0, 2.5, 3.0, 3.5],
            EqPreset::Pop => [-1.0, 1.5, 3.0, 3.5, 2.0, 0.0, -1.0, 1.5, 2.5, 2.0],
            EqPreset::Rock => [4.0, 3.0, 1.5, -1.0, -1.5, 0.5, 2.5, 3.5, 4.0, 3.0],
            EqPreset::Electronic => [5.0, 4.0, 1.5, 0.0, -1.5, 1.0, 2.5, 3.5, 4.5, 4.0],
            EqPreset::Custom => [0.0; EQ_BANDS],
        }
    }
}

/// Mode ReplayGain untuk menyamakan kenyaringan antar lagu/album
#[derive(PartialEq, Eq, Clone, Copy, Serialize, Deserialize, Debug)]
pub enum ReplayGainMode {
    Off,
    Track,
    Album,
}

impl Default for ReplayGainMode {
    fn default() -> Self {
        Self::Off
    }
}

impl ReplayGainMode {
    pub const ALL: [ReplayGainMode; 3] = [
        ReplayGainMode::Off,
        ReplayGainMode::Track,
        ReplayGainMode::Album,
    ];

    pub fn label_lang(&self, lang: AppLanguage) -> &'static str {
        match self {
            ReplayGainMode::Off => tr(lang, "Mati", "Off"),
            ReplayGainMode::Track => tr(lang, "Per Lagu", "Track"),
            ReplayGainMode::Album => tr(lang, "Per Album", "Album"),
        }
    }
}

/// Profil EQ kustom per IEM / Headphone / Speaker yang disimpan pengguna
#[derive(Clone, Serialize, Deserialize, Debug, PartialEq)]
#[serde(default)]
pub struct CustomEqProfile {
    pub name: String,
    pub bands_db: [f32; EQ_BANDS],
    pub preamp_db: f32,
}

impl Default for CustomEqProfile {
    fn default() -> Self {
        Self {
            name: "Profil Saya".to_string(),
            bands_db: [0.0; EQ_BANDS],
            preamp_db: 0.0,
        }
    }
}

/// Konfigurasi DSP & Equalizer 10-band yang disimpan di `config.json`
#[derive(Clone, Serialize, Deserialize, Debug)]
#[serde(default)]
pub struct DspConfig {
    pub enabled: bool,
    pub preset: EqPreset,
    pub bands_db: [f32; EQ_BANDS],
    pub preamp_db: f32,
    /// Keseimbangan kanal stereo: -1.0 (Kiri penuh), 0.0 (Tengah), +1.0 (Kanan penuh)
    pub balance: f32,
    /// Tone Control: Low-Shelf Bass Boost/Cut (-12..+12 dB @ 100 Hz)
    pub bass_db: f32,
    /// Tone Control: High-Shelf Treble Boost/Cut (-12..+12 dB @ 8 kHz)
    pub treble_db: f32,
    /// Lebar panggung stereo (Mid-Side): 0.0 (Mono) .. 1.0 (Normal) .. 2.0 (Lebar)
    pub stereo_width: f32,
    /// Crossfeed headphone natural (0.0 = mati .. 1.0 = penuh)
    pub crossfeed: f32,
    /// Durasi Crossfade antar lagu dalam detik (0.0 = mati .. 12.0s)
    pub crossfade_secs: f32,
    pub replay_gain: ReplayGainMode,
    pub custom_profiles: Vec<CustomEqProfile>,
    pub active_profile_name: Option<String>,
}

impl Default for DspConfig {
    fn default() -> Self {
        Self {
            enabled: false,
            preset: EqPreset::Flat,
            bands_db: [0.0; EQ_BANDS],
            preamp_db: 0.0,
            balance: 0.0,
            bass_db: 0.0,
            treble_db: 0.0,
            stereo_width: 1.0,
            crossfeed: 0.0,
            crossfade_secs: 0.0,
            replay_gain: ReplayGainMode::Off,
            custom_profiles: Vec::new(),
            active_profile_name: None,
        }
    }
}

impl DspConfig {
    pub fn apply_preset(&mut self, preset: EqPreset) {
        self.preset = preset;
        self.active_profile_name = None;
        if preset != EqPreset::Custom {
            self.bands_db = preset.gains();
        }
    }

    pub fn apply_custom_profile(&mut self, idx: usize) {
        if let Some(p) = self.custom_profiles.get(idx) {
            self.preset = EqPreset::Custom;
            self.bands_db = p.bands_db;
            self.preamp_db = p.preamp_db;
            self.active_profile_name = Some(p.name.clone());
            self.enabled = true;
        }
    }

    /// Hitung respons magnitudo analitik (dalam dB) dari seluruh filter 10-band + preamp
    /// untuk menggambar kurva frekuensi EQ yang akurat secara matematis.
    pub fn magnitude_db_at(&self, freq_hz: f32, sample_rate: f32) -> f32 {
        if !self.enabled {
            return 0.0;
        }
        let omega = TAU * freq_hz.min(sample_rate * 0.48) / sample_rate;
        let cos1 = omega.cos();
        let sin1 = omega.sin();
        let cos2 = (2.0 * omega).cos();
        let sin2 = (2.0 * omega).sin();

        let mut total_db = self.preamp_db;
        let eval_biquad = |c: BiquadCoeffs| -> f32 {
            let nr = c.b0 + c.b1 * cos1 + c.b2 * cos2;
            let ni = -c.b1 * sin1 - c.b2 * sin2;
            let dr = 1.0 + c.a1 * cos1 + c.a2 * cos2;
            let di = -c.a1 * sin1 - c.a2 * sin2;
            let num_sq = nr * nr + ni * ni;
            let den_sq = (dr * dr + di * di).max(1e-12);
            10.0 * (num_sq / den_sq).max(1e-12).log10()
        };
        for (i, &gain_db) in self.bands_db.iter().enumerate() {
            if gain_db.abs() < 0.02 {
                continue;
            }
            total_db += eval_biquad(BiquadCoeffs::peaking(EQ_FREQS[i], sample_rate, gain_db, EQ_Q));
        }
        if self.bass_db.abs() >= 0.02 {
            total_db += eval_biquad(BiquadCoeffs::low_shelf(100.0, sample_rate, self.bass_db));
        }
        if self.treble_db.abs() >= 0.02 {
            total_db += eval_biquad(BiquadCoeffs::high_shelf(8000.0, sample_rate, self.treble_db));
        }
        total_db
    }
}

/// Handle thread-safe berlatensi rendah antara UI dan audio thread (zero-blocking dengan revision counter)
#[derive(Clone)]
pub struct DspHandle {
    params: Arc<Mutex<DspConfig>>,
    revision: Arc<AtomicU64>,
    track_rg_bits: Arc<AtomicU32>,
}

impl DspHandle {
    pub fn new(initial: DspConfig) -> Self {
        Self {
            params: Arc::new(Mutex::new(initial)),
            revision: Arc::new(AtomicU64::new(1)),
            track_rg_bits: Arc::new(AtomicU32::new(0.0_f32.to_bits())),
        }
    }

    pub fn update(&self, cfg: DspConfig) {
        if let Ok(mut g) = self.params.lock() {
            *g = cfg;
        }
        self.revision.fetch_add(1, Ordering::Release);
    }

    pub fn set_track_replay_gain_db(&self, db: f32) {
        self.track_rg_bits
            .store(db.clamp(-18.0, 12.0).to_bits(), Ordering::Release);
        self.revision.fetch_add(1, Ordering::Release);
    }

    pub fn track_replay_gain_db(&self) -> f32 {
        f32::from_bits(self.track_rg_bits.load(Ordering::Acquire))
    }

    #[inline]
    pub fn revision(&self) -> u64 {
        self.revision.load(Ordering::Acquire)
    }

    pub fn try_snapshot(&self) -> Option<DspConfig> {
        self.params.try_lock().ok().map(|g| g.clone())
    }

    pub fn snapshot(&self) -> DspConfig {
        self.params.lock().map(|g| g.clone()).unwrap_or_default()
    }
}

#[derive(Clone, Copy)]
pub struct BiquadCoeffs {
    pub b0: f32,
    pub b1: f32,
    pub b2: f32,
    pub a1: f32,
    pub a2: f32,
}

impl BiquadCoeffs {
    pub const IDENTITY: Self = Self {
        b0: 1.0,
        b1: 0.0,
        b2: 0.0,
        a1: 0.0,
        a2: 0.0,
    };

    /// Koefisien Peaking EQ standar RBJ Audio EQ Cookbook
    pub fn peaking(freq_hz: f32, sample_rate: f32, gain_db: f32, q: f32) -> Self {
        if gain_db.abs() < 0.02 {
            return Self::IDENTITY;
        }
        let clamped_f = freq_hz.clamp(10.0, sample_rate * 0.45);
        let a = 10.0_f32.powf(gain_db.clamp(EQ_MIN_DB, EQ_MAX_DB) / 40.0);
        let omega = TAU * clamped_f / sample_rate;
        let cos_w = omega.cos();
        let sin_w = omega.sin();
        let alpha = sin_w / (2.0 * q);

        let b0 = 1.0 + alpha * a;
        let b1 = -2.0 * cos_w;
        let b2 = 1.0 - alpha * a;
        let a0 = 1.0 + alpha / a;
        let a1 = -2.0 * cos_w;
        let a2 = 1.0 - alpha / a;

        let inv_a0 = 1.0 / a0;
        Self {
            b0: b0 * inv_a0,
            b1: b1 * inv_a0,
            b2: b2 * inv_a0,
            a1: a1 * inv_a0,
            a2: a2 * inv_a0,
        }
    }

    /// Koefisien Low-Shelf RBJ untuk Tone Control Bass
    pub fn low_shelf(freq_hz: f32, sample_rate: f32, gain_db: f32) -> Self {
        if gain_db.abs() < 0.02 {
            return Self::IDENTITY;
        }
        let clamped_f = freq_hz.clamp(20.0, sample_rate * 0.45);
        let a = 10.0_f32.powf(gain_db.clamp(EQ_MIN_DB, EQ_MAX_DB) / 40.0);
        let omega = TAU * clamped_f / sample_rate;
        let cos_w = omega.cos();
        let sin_w = omega.sin();
        let alpha = sin_w / 2.0 * (2.0_f32).sqrt();
        let two_sqrt_a_alpha = 2.0 * a.sqrt() * alpha;

        let b0 = a * ((a + 1.0) - (a - 1.0) * cos_w + two_sqrt_a_alpha);
        let b1 = 2.0 * a * ((a - 1.0) - (a + 1.0) * cos_w);
        let b2 = a * ((a + 1.0) - (a - 1.0) * cos_w - two_sqrt_a_alpha);
        let a0 = (a + 1.0) + (a - 1.0) * cos_w + two_sqrt_a_alpha;
        let a1 = -2.0 * ((a - 1.0) + (a + 1.0) * cos_w);
        let a2 = (a + 1.0) + (a - 1.0) * cos_w - two_sqrt_a_alpha;

        let inv_a0 = 1.0 / a0;
        Self {
            b0: b0 * inv_a0,
            b1: b1 * inv_a0,
            b2: b2 * inv_a0,
            a1: a1 * inv_a0,
            a2: a2 * inv_a0,
        }
    }

    /// Koefisien High-Shelf RBJ untuk Tone Control Treble
    pub fn high_shelf(freq_hz: f32, sample_rate: f32, gain_db: f32) -> Self {
        if gain_db.abs() < 0.02 {
            return Self::IDENTITY;
        }
        let clamped_f = freq_hz.clamp(20.0, sample_rate * 0.45);
        let a = 10.0_f32.powf(gain_db.clamp(EQ_MIN_DB, EQ_MAX_DB) / 40.0);
        let omega = TAU * clamped_f / sample_rate;
        let cos_w = omega.cos();
        let sin_w = omega.sin();
        let alpha = sin_w / 2.0 * (2.0_f32).sqrt();
        let two_sqrt_a_alpha = 2.0 * a.sqrt() * alpha;

        let b0 = a * ((a + 1.0) + (a - 1.0) * cos_w + two_sqrt_a_alpha);
        let b1 = -2.0 * a * ((a - 1.0) + (a + 1.0) * cos_w);
        let b2 = a * ((a + 1.0) + (a - 1.0) * cos_w - two_sqrt_a_alpha);
        let a0 = (a + 1.0) - (a - 1.0) * cos_w + two_sqrt_a_alpha;
        let a1 = 2.0 * ((a - 1.0) - (a + 1.0) * cos_w);
        let a2 = (a + 1.0) - (a - 1.0) * cos_w - two_sqrt_a_alpha;

        let inv_a0 = 1.0 / a0;
        Self {
            b0: b0 * inv_a0,
            b1: b1 * inv_a0,
            b2: b2 * inv_a0,
            a1: a1 * inv_a0,
            a2: a2 * inv_a0,
        }
    }
}

#[derive(Clone, Copy, Default)]
struct BiquadState {
    z1: f32,
    z2: f32,
}

impl BiquadState {
    #[inline]
    fn process(&mut self, x: f32, c: &BiquadCoeffs) -> f32 {
        let y = c.b0 * x + self.z1;
        self.z1 = c.b1 * x - c.a1 * y + self.z2;
        self.z2 = c.b2 * x - c.a2 * y;
        if !self.z1.is_finite() || !self.z2.is_finite() {
            self.z1 = 0.0;
            self.z2 = 0.0;
            return x;
        }
        y
    }

    fn reset(&mut self) {
        self.z1 = 0.0;
        self.z2 = 0.0;
    }
}

/// Mesin pemroses DSP stereo real-time (10-Band Peaking EQ + Tone Control + Stereo Width + Crossfeed + Preamp + Soft Limiter + L/R Balance)
pub struct DspProcessor {
    handle: DspHandle,
    applied_rev: u64,
    sample_rate: f32,
    cfg: DspConfig,
    coeffs: [BiquadCoeffs; EQ_BANDS],
    bass_coeffs: BiquadCoeffs,
    treble_coeffs: BiquadCoeffs,
    active_indices: [usize; EQ_BANDS],
    active_count: usize,
    passthrough: bool,
    preamp_lin: f32,
    rg_lin: f32,
    bal_l: f32,
    bal_r: f32,
    state_l: [BiquadState; EQ_BANDS],
    state_r: [BiquadState; EQ_BANDS],
    bass_state: [BiquadState; 2],
    treble_state: [BiquadState; 2],
    prev_l: f32,
    prev_r: f32,
    xf_lp_l: f32,
    xf_lp_r: f32,
}

impl DspProcessor {
    pub fn new(handle: DspHandle, sample_rate: f32) -> Self {
        let cfg = handle.snapshot();
        let rev = handle.revision();
        let mut p = Self {
            handle,
            applied_rev: rev,
            sample_rate: sample_rate.max(8000.0),
            cfg,
            coeffs: [BiquadCoeffs::IDENTITY; EQ_BANDS],
            bass_coeffs: BiquadCoeffs::IDENTITY,
            treble_coeffs: BiquadCoeffs::IDENTITY,
            active_indices: [0; EQ_BANDS],
            active_count: 0,
            passthrough: true,
            preamp_lin: 1.0,
            rg_lin: 1.0,
            bal_l: 1.0,
            bal_r: 1.0,
            state_l: [BiquadState::default(); EQ_BANDS],
            state_r: [BiquadState::default(); EQ_BANDS],
            bass_state: [BiquadState::default(); 2],
            treble_state: [BiquadState::default(); 2],
            prev_l: 0.0,
            prev_r: 0.0,
            xf_lp_l: 0.0,
            xf_lp_r: 0.0,
        };
        p.rebuild_coeffs();
        p
    }

    pub fn set_sample_rate(&mut self, sample_rate: f32) {
        let sr = sample_rate.max(8000.0);
        if (sr - self.sample_rate).abs() > 1.0 {
            self.sample_rate = sr;
            self.rebuild_coeffs();
            self.reset_state();
        }
    }

    pub fn reset_state(&mut self) {
        for s in &mut self.state_l {
            s.reset();
        }
        for s in &mut self.state_r {
            s.reset();
        }
        for s in &mut self.bass_state {
            s.reset();
        }
        for s in &mut self.treble_state {
            s.reset();
        }
        self.prev_l = 0.0;
        self.prev_r = 0.0;
        self.xf_lp_l = 0.0;
        self.xf_lp_r = 0.0;
    }

    #[inline]
    pub fn sync_if_changed(&mut self) {
        let rev = self.handle.revision();
        if rev != self.applied_rev {
            if let Some(next_cfg) = self.handle.try_snapshot() {
                let was_enabled = self.cfg.enabled;
                self.cfg = next_cfg;
                self.applied_rev = rev;
                self.rebuild_coeffs();
                if was_enabled != self.cfg.enabled {
                    self.reset_state();
                }
            }
        }
    }

    fn rebuild_coeffs(&mut self) {
        self.preamp_lin = 10.0_f32.powf(self.cfg.preamp_db.clamp(EQ_MIN_DB, EQ_MAX_DB) / 20.0);
        let rg_db = if self.cfg.replay_gain != ReplayGainMode::Off {
            self.handle.track_replay_gain_db()
        } else {
            0.0
        };
        self.rg_lin = 10.0_f32.powf(rg_db / 20.0);

        let b = self.cfg.balance.clamp(-1.0, 1.0);
        self.bal_l = if b > 0.0 { 1.0 - b } else { 1.0 };
        self.bal_r = if b < 0.0 { 1.0 + b } else { 1.0 };

        self.active_count = 0;
        for i in 0..EQ_BANDS {
            let g = self.cfg.bands_db[i].clamp(EQ_MIN_DB, EQ_MAX_DB);
            if g.abs() >= 0.02 {
                self.coeffs[i] = BiquadCoeffs::peaking(EQ_FREQS[i], self.sample_rate, g, EQ_Q);
                self.active_indices[self.active_count] = i;
                self.active_count += 1;
            } else {
                self.coeffs[i] = BiquadCoeffs::IDENTITY;
            }
        }

        self.bass_coeffs = BiquadCoeffs::low_shelf(100.0, self.sample_rate, self.cfg.bass_db);
        self.treble_coeffs =
            BiquadCoeffs::high_shelf(8000.0, self.sample_rate, self.cfg.treble_db);

        let eq_needed = self.cfg.enabled
            && (self.active_count > 0
                || self.cfg.preamp_db.abs() >= 0.02
                || self.cfg.bass_db.abs() >= 0.02
                || self.cfg.treble_db.abs() >= 0.02);
        let spatial_needed =
            (self.cfg.stereo_width - 1.0).abs() >= 0.01 || self.cfg.crossfeed >= 0.01;
        let rg_needed = rg_db.abs() >= 0.02;
        let bal_needed = b.abs() >= 0.005;
        self.passthrough = !eq_needed && !spatial_needed && !rg_needed && !bal_needed;
    }

    #[inline]
    pub fn is_passthrough(&self) -> bool {
        self.passthrough
    }

    #[inline]
    pub fn process_sample(&mut self, x: f32, channel: usize) -> f32 {
        if self.passthrough {
            return x;
        }
        let mut y = x * self.rg_lin;

        if self.cfg.enabled {
            y *= self.preamp_lin;
            let states = if channel == 0 {
                &mut self.state_l
            } else {
                &mut self.state_r
            };
            for k in 0..self.active_count {
                let idx = self.active_indices[k];
                y = states[idx].process(y, &self.coeffs[idx]);
            }
            if self.cfg.bass_db.abs() >= 0.02 {
                y = self.bass_state[channel.min(1)].process(y, &self.bass_coeffs);
            }
            if self.cfg.treble_db.abs() >= 0.02 {
                y = self.treble_state[channel.min(1)].process(y, &self.treble_coeffs);
            }
        }

        // Spatial: Stereo Width (Mid-Side) & Headphone Crossfeed
        if channel == 0 {
            self.prev_l = y;
            self.xf_lp_l += 0.085 * (y - self.xf_lp_l);
            let width = self.cfg.stereo_width.clamp(0.0, 2.0);
            if (width - 1.0).abs() >= 0.01 {
                let mid = 0.5 * (y + self.prev_r);
                let side = 0.5 * (y - self.prev_r) * width;
                y = mid + side;
            }
            let cf = self.cfg.crossfeed.clamp(0.0, 1.0);
            if cf >= 0.01 {
                let blend = cf * 0.28;
                y = y * (1.0 - blend * 0.5) + self.xf_lp_r * blend;
            }
            y *= self.bal_l;
        } else if channel == 1 {
            self.prev_r = y;
            self.xf_lp_r += 0.085 * (y - self.xf_lp_r);
            let width = self.cfg.stereo_width.clamp(0.0, 2.0);
            if (width - 1.0).abs() >= 0.01 {
                let mid = 0.5 * (self.prev_l + y);
                let side = 0.5 * (y - self.prev_l) * width;
                y = mid + side;
            }
            let cf = self.cfg.crossfeed.clamp(0.0, 1.0);
            if cf >= 0.01 {
                let blend = cf * 0.28;
                y = y * (1.0 - blend * 0.5) + self.xf_lp_l * blend;
            }
            y *= self.bal_r;
        }

        soft_limit(y)
    }
}

/// Parser profil AutoEq (`.txt`) — mendukung format `GraphicEQ:` dan `Filter N: ON PK Fc ... Gain ... dB`
pub fn parse_autoeq_txt(content: &str) -> Option<(Option<f32>, [f32; EQ_BANDS])> {
    let mut preamp: Option<f32> = None;
    let mut graphic_pts: Vec<(f32, f32)> = Vec::new();
    let mut parametric_filters: Vec<(f32, f32, f32)> = Vec::new();

    for raw_line in content.lines() {
        let line = raw_line.trim();
        if line.is_empty() || line.starts_with('#') {
            continue;
        }
        let low = line.to_ascii_lowercase();
        if let Some(rest) = low.strip_prefix("preamp:") {
            let num_str: String = rest
                .trim()
                .chars()
                .take_while(|c| c.is_ascii_digit() || *c == '-' || *c == '+' || *c == '.')
                .collect();
            if let Ok(v) = num_str.parse::<f32>() {
                preamp = Some(v.clamp(EQ_MIN_DB, EQ_MAX_DB));
            }
        } else if let Some(idx) = low.find("graphiceq:") {
            let after = &line[idx + "graphiceq:".len()..];
            for pair in after.split(';') {
                let mut nums = pair.split_whitespace().filter_map(|s| s.parse::<f32>().ok());
                if let (Some(freq), Some(gain)) = (nums.next(), nums.next()) {
                    if freq > 0.0 {
                        graphic_pts.push((freq, gain.clamp(EQ_MIN_DB, EQ_MAX_DB)));
                    }
                }
            }
        } else if low.starts_with("filter") && low.contains(" on ") && low.contains(" pk ") {
            let tokens: Vec<&str> = line.split_whitespace().collect();
            let mut fc: Option<f32> = None;
            let mut gain: Option<f32> = None;
            let mut q: f32 = EQ_Q;
            for w in tokens.windows(2) {
                match w[0].to_ascii_lowercase().as_str() {
                    "fc" => fc = w[1].parse::<f32>().ok(),
                    "gain" => gain = w[1].parse::<f32>().ok(),
                    "q" => {
                        if let Ok(qv) = w[1].parse::<f32>() {
                            q = qv.clamp(0.1, 12.0);
                        }
                    }
                    _ => {}
                }
            }
            if let (Some(f), Some(g)) = (fc, gain) {
                parametric_filters.push((f, g, q));
            }
        }
    }

    if !graphic_pts.is_empty() {
        graphic_pts.sort_by(|a, b| a.0.total_cmp(&b.0));
        let mut bands = [0.0_f32; EQ_BANDS];
        for (bi, &target_f) in EQ_FREQS.iter().enumerate() {
            let log_t = target_f.log10();
            if target_f <= graphic_pts[0].0 {
                bands[bi] = graphic_pts[0].1;
            } else if target_f >= graphic_pts[graphic_pts.len() - 1].0 {
                bands[bi] = graphic_pts[graphic_pts.len() - 1].1;
            } else {
                for w in graphic_pts.windows(2) {
                    if target_f >= w[0].0 && target_f <= w[1].0 {
                        let l0 = w[0].0.log10();
                        let l1 = w[1].0.log10();
                        let t = if (l1 - l0).abs() > 1e-6 {
                            (log_t - l0) / (l1 - l0)
                        } else {
                            0.0
                        };
                        bands[bi] = (w[0].1 + (w[1].1 - w[0].1) * t).clamp(EQ_MIN_DB, EQ_MAX_DB);
                        break;
                    }
                }
            }
        }
        return Some((preamp, bands));
    }

    if !parametric_filters.is_empty() {
        let sr = 48000.0_f32;
        let mut bands = [0.0_f32; EQ_BANDS];
        for (bi, &target_f) in EQ_FREQS.iter().enumerate() {
            let omega = TAU * target_f.min(sr * 0.48) / sr;
            let cos1 = omega.cos();
            let sin1 = omega.sin();
            let cos2 = (2.0 * omega).cos();
            let sin2 = (2.0 * omega).sin();
            let mut sum_db = 0.0_f32;
            for &(fc, gain, q) in &parametric_filters {
                let c = BiquadCoeffs::peaking(fc, sr, gain, q);
                let nr = c.b0 + c.b1 * cos1 + c.b2 * cos2;
                let ni = -c.b1 * sin1 - c.b2 * sin2;
                let dr = 1.0 + c.a1 * cos1 + c.a2 * cos2;
                let di = -c.a1 * sin1 - c.a2 * sin2;
                sum_db += 10.0 * ((nr * nr + ni * ni) / (dr * dr + di * di).max(1e-12)).max(1e-12).log10();
            }
            bands[bi] = sum_db.clamp(EQ_MIN_DB, EQ_MAX_DB);
        }
        return Some((preamp, bands));
    }

    None
}

/// Soft-clipper transparan: bit-accurate hingga ±0.92, lalu melengkung halus (tanh) agar bebas distorsi keras
#[inline]
fn soft_limit(x: f32) -> f32 {
    const KNEE: f32 = 0.92;
    const HEADROOM: f32 = 1.0 - KNEE;
    let abs_x = x.abs();
    if abs_x <= KNEE {
        x
    } else {
        let excess = (abs_x - KNEE) / HEADROOM;
        x.signum() * (KNEE + HEADROOM * excess.tanh())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn flat_and_bypass_magnitude_is_zero_db() {
        let mut cfg = DspConfig::default();
        assert!((cfg.magnitude_db_at(1000.0, 48000.0)).abs() < 1e-4);

        cfg.enabled = true;
        assert!((cfg.magnitude_db_at(1000.0, 48000.0)).abs() < 1e-4);
    }

    #[test]
    fn peaking_band_matches_target_gain() {
        let mut cfg = DspConfig::default();
        cfg.enabled = true;
        cfg.bands_db[5] = 6.0; // 1 kHz +6 dB
        let at_1k = cfg.magnitude_db_at(1000.0, 48000.0);
        let at_31 = cfg.magnitude_db_at(31.0, 48000.0);
        assert!((at_1k - 6.0).abs() < 0.15, "Expected ~6 dB at 1 kHz, got {at_1k}");
        assert!(at_31.abs() < 0.25, "Expected ~0 dB at 31 Hz, got {at_31}");
    }

    #[test]
    fn soft_limiter_is_transparent_below_knee_and_bounded_above() {
        assert_eq!(soft_limit(0.5), 0.5);
        assert_eq!(soft_limit(-0.9), -0.9);
        let gentle = soft_limit(1.05);
        assert!(gentle > 0.92 && gentle < 1.0);
        assert!(soft_limit(4.0) <= 1.0 && soft_limit(4.0) > 0.99);
        assert!(soft_limit(-4.0) >= -1.0 && soft_limit(-4.0) < -0.99);
    }

    #[test]
    fn channel_balance_attenuates_opposite_channel() {
        let mut cfg = DspConfig::default();
        cfg.balance = 0.5; // Geser 50% ke Kanan -> Kiri diredam 50%
        let handle = DspHandle::new(cfg);
        let mut proc = DspProcessor::new(handle, 48000.0);
        let out_l = proc.process_sample(0.6, 0);
        let out_r = proc.process_sample(0.6, 1);
        assert!((out_l - 0.3).abs() < 1e-5);
        assert!((out_r - 0.6).abs() < 1e-5);
    }

    #[test]
    fn autoeq_graphic_and_parametric_parsers_work() {
        let gfx = "Preamp: -4.5 dB\nGraphicEQ: 31 2.0; 1000 -3.0; 16000 4.0";
        let (pre, bands) = parse_autoeq_txt(gfx).expect("parse GraphicEQ");
        assert!((pre.unwrap() + 4.5).abs() < 1e-4);
        assert!((bands[0] - 2.0).abs() < 1e-4);
        assert!((bands[5] + 3.0).abs() < 0.2);
        assert!((bands[9] - 4.0).abs() < 1e-4);

        let peq = "Preamp: -3.0 dB\nFilter 1: ON PK Fc 1000 Hz Gain 5.0 dB Q 1.41";
        let (pre2, bands2) = parse_autoeq_txt(peq).expect("parse ParametricEQ");
        assert!((pre2.unwrap() + 3.0).abs() < 1e-4);
        assert!(bands2[5] > 4.5);
    }
}
