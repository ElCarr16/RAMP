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
        for (i, &gain_db) in self.bands_db.iter().enumerate() {
            if gain_db.abs() < 0.02 {
                continue;
            }
            let c = BiquadCoeffs::peaking(EQ_FREQS[i], sample_rate, gain_db, EQ_Q);
            let nr = c.b0 + c.b1 * cos1 + c.b2 * cos2;
            let ni = -c.b1 * sin1 - c.b2 * sin2;
            let dr = 1.0 + c.a1 * cos1 + c.a2 * cos2;
            let di = -c.a1 * sin1 - c.a2 * sin2;
            let num_sq = nr * nr + ni * ni;
            let den_sq = (dr * dr + di * di).max(1e-12);
            total_db += 10.0 * (num_sq / den_sq).max(1e-12).log10();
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

/// Mesin pemroses DSP stereo real-time (10-Band Peaking EQ + Preamp + Soft Limiter + L/R Balance)
pub struct DspProcessor {
    handle: DspHandle,
    applied_rev: u64,
    sample_rate: f32,
    cfg: DspConfig,
    coeffs: [BiquadCoeffs; EQ_BANDS],
    active_indices: [usize; EQ_BANDS],
    active_count: usize,
    passthrough: bool,
    preamp_lin: f32,
    rg_lin: f32,
    bal_l: f32,
    bal_r: f32,
    state_l: [BiquadState; EQ_BANDS],
    state_r: [BiquadState; EQ_BANDS],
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
            active_indices: [0; EQ_BANDS],
            active_count: 0,
            passthrough: true,
            preamp_lin: 1.0,
            rg_lin: 1.0,
            bal_l: 1.0,
            bal_r: 1.0,
            state_l: [BiquadState::default(); EQ_BANDS],
            state_r: [BiquadState::default(); EQ_BANDS],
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

        let eq_needed =
            self.cfg.enabled && (self.active_count > 0 || self.cfg.preamp_db.abs() >= 0.02);
        let rg_needed = rg_db.abs() >= 0.02;
        let bal_needed = b.abs() >= 0.005;
        self.passthrough = !eq_needed && !rg_needed && !bal_needed;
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
        }

        if channel == 0 {
            y *= self.bal_l;
        } else if channel == 1 {
            y *= self.bal_r;
        }

        soft_limit(y)
    }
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
}
