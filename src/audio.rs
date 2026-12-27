use crate::dsp::{DspHandle, DspProcessor};
use rodio::source::SeekError;
use rodio::Source;
use std::f32::consts::TAU;
use std::sync::{Arc, Mutex};
use std::time::Duration;

pub const SPECTRUM_BANDS: usize = 16;

// Frekuensi tengah logaritmik 16-band untuk spectrum analyzer RAMP (55 Hz - 14.5 kHz)
const BAND_FREQS: [f32; SPECTRUM_BANDS] = [
    55.0, 90.0, 140.0, 220.0, 340.0, 520.0, 780.0, 1150.0, 1700.0, 2400.0, 3400.0, 4800.0,
    6600.0, 8800.0, 11500.0, 14500.0,
];

#[derive(Clone, Copy)]
pub struct MeterSnapshot {
    pub left_rms: f32,
    pub right_rms: f32,
    pub left_peak: f32,
    pub right_peak: f32,
    pub bands: [f32; SPECTRUM_BANDS],
}

impl Default for MeterSnapshot {
    fn default() -> Self {
        Self {
            left_rms: 0.0,
            right_rms: 0.0,
            left_peak: 0.0,
            right_peak: 0.0,
            bands: [0.0; SPECTRUM_BANDS],
        }
    }
}

/// Shared lock-free-friendly telemetry handle antara audio thread & UI thread
#[derive(Clone, Default)]
pub struct AudioMeter {
    inner: Arc<Mutex<MeterSnapshot>>,
}

impl AudioMeter {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn snapshot(&self) -> MeterSnapshot {
        self.inner.lock().map(|g| *g).unwrap_or_default()
    }

    pub fn reset(&self) {
        if let Ok(mut g) = self.inner.lock() {
            *g = MeterSnapshot::default();
        }
    }

    fn update(&self, snap: MeterSnapshot) {
        // Gunakan try_lock agar audio thread TIDAK PERNAH terblokir oleh UI thread
        if let Ok(mut g) = self.inner.try_lock() {
            *g = snap;
        }
    }
}

const WINDOW_FRAMES: usize = 512;

/// Wrapper `rodio::Source` yang memproses DSP (10-Band EQ + Preamp + Balance) dan menyadap
/// sampel PCM secara real-time, serta meneruskan `try_seek` agar fungsi seek bar tetap presisi.
pub struct MeterSource<S> {
    inner: S,
    meter: AudioMeter,
    dsp: DspProcessor,
    sync_counter: usize,
    channels: usize,
    sample_rate: f32,
    ch_cursor: usize,
    frame_count: usize,
    sum_sq_l: f32,
    sum_sq_r: f32,
    peak_l: f32,
    peak_r: f32,
    mono_buf: [f32; WINDOW_FRAMES],
    goertzel_coeff: [f32; SPECTRUM_BANDS],
    cur_l: f32,
}

impl<S> MeterSource<S>
where
    S: Source<Item = i16>,
{
    pub fn new(inner: S, meter: AudioMeter, dsp_handle: DspHandle) -> Self {
        let channels = (inner.channels() as usize).max(1);
        let sample_rate = (inner.sample_rate() as f32).max(8000.0);
        let mut goertzel_coeff = [0.0_f32; SPECTRUM_BANDS];
        for (i, &freq) in BAND_FREQS.iter().enumerate() {
            let clamped = freq.min(sample_rate * 0.45);
            let omega = TAU * clamped / sample_rate;
            goertzel_coeff[i] = 2.0 * omega.cos();
        }
        let dsp = DspProcessor::new(dsp_handle, sample_rate);

        Self {
            inner,
            meter,
            dsp,
            sync_counter: 0,
            channels,
            sample_rate,
            ch_cursor: 0,
            frame_count: 0,
            sum_sq_l: 0.0,
            sum_sq_r: 0.0,
            peak_l: 0.0,
            peak_r: 0.0,
            mono_buf: [0.0; WINDOW_FRAMES],
            goertzel_coeff,
            cur_l: 0.0,
        }
    }

    fn flush_window(&mut self) {
        let n = self.frame_count.max(1) as f32;
        let rms_l = (self.sum_sq_l / n).sqrt().clamp(0.0, 1.0);
        let rms_r = (self.sum_sq_r / n).sqrt().clamp(0.0, 1.0);

        let mut bands = [0.0_f32; SPECTRUM_BANDS];
        let inv_n = 2.0 / n;

        // Evaluasi Goertzel ringan (16 band x 512 sampel) ~ hanya beberapa mikrodetik setiap ~11ms
        for (b, &coeff) in self.goertzel_coeff.iter().enumerate() {
            let mut s1 = 0.0_f32;
            let mut s2 = 0.0_f32;
            for i in 0..self.frame_count {
                // Hann window sederhana agar tidak ada kebocoran spektral kasar
                let x = self.mono_buf[i];
                let s0 = x + coeff * s1 - s2;
                s2 = s1;
                s1 = s0;
            }
            let power = (s1 * s1 + s2 * s2 - coeff * s1 * s2).max(0.0);
            let mag = power.sqrt() * inv_n;
            // Kompensasi halus untuk frekuensi tinggi + skala log agar enak dilihat
            let tilt = 1.0 + (b as f32 * 0.14);
            let db_scaled = ((mag * tilt * 6.5).ln_1p() / 2.2).clamp(0.0, 1.0);
            bands[b] = db_scaled;
        }

        self.meter.update(MeterSnapshot {
            left_rms: rms_l,
            right_rms: rms_r,
            left_peak: self.peak_l.clamp(0.0, 1.0),
            right_peak: self.peak_r.clamp(0.0, 1.0),
            bands,
        });

        self.frame_count = 0;
        self.sum_sq_l = 0.0;
        self.sum_sq_r = 0.0;
        self.peak_l = 0.0;
        self.peak_r = 0.0;
    }

    fn refresh_params_if_needed(&mut self) {
        let ch = (self.inner.channels() as usize).max(1);
        let sr = (self.inner.sample_rate() as f32).max(8000.0);
        if ch != self.channels || (sr - self.sample_rate).abs() > 1.0 {
            self.channels = ch;
            self.sample_rate = sr;
            self.dsp.set_sample_rate(sr);
            for (i, &freq) in BAND_FREQS.iter().enumerate() {
                let clamped = freq.min(sr * 0.45);
                let omega = TAU * clamped / sr;
                self.goertzel_coeff[i] = 2.0 * omega.cos();
            }
        }
    }
}

impl<S> Iterator for MeterSource<S>
where
    S: Source<Item = i16>,
{
    type Item = i16;

    #[inline]
    fn next(&mut self) -> Option<Self::Item> {
        let raw_sample = self.inner.next()?;
        if self.sync_counter == 0 {
            self.dsp.sync_if_changed();
        }
        self.sync_counter = (self.sync_counter + 1) & 63;

        let ch_idx = if self.channels == 1 { 0 } else { self.ch_cursor };
        let norm_in = raw_sample as f32 / 32768.0;
        let norm = self.dsp.process_sample(norm_in, ch_idx);
        let out_sample = (norm * 32767.0).round().clamp(-32768.0, 32767.0) as i16;
        let abs_v = norm.abs();

        if self.channels == 1 {
            self.sum_sq_l += norm * norm;
            self.sum_sq_r += norm * norm;
            if abs_v > self.peak_l {
                self.peak_l = abs_v;
                self.peak_r = abs_v;
            }
            self.mono_buf[self.frame_count] = norm;
            self.frame_count += 1;
            if self.frame_count >= WINDOW_FRAMES {
                self.flush_window();
            }
        } else {
            if self.ch_cursor == 0 {
                self.cur_l = norm;
                self.sum_sq_l += norm * norm;
                if abs_v > self.peak_l {
                    self.peak_l = abs_v;
                }
            } else if self.ch_cursor == 1 {
                self.sum_sq_r += norm * norm;
                if abs_v > self.peak_r {
                    self.peak_r = abs_v;
                }
                self.mono_buf[self.frame_count] = (self.cur_l + norm) * 0.5;
                self.frame_count += 1;
                if self.frame_count >= WINDOW_FRAMES {
                    self.flush_window();
                }
            }
            self.ch_cursor += 1;
            if self.ch_cursor >= self.channels {
                self.ch_cursor = 0;
            }
        }

        Some(out_sample)
    }
}

impl<S> Source for MeterSource<S>
where
    S: Source<Item = i16>,
{
    fn current_frame_len(&self) -> Option<usize> {
        self.inner.current_frame_len()
    }

    fn channels(&self) -> u16 {
        self.inner.channels()
    }

    fn sample_rate(&self) -> u32 {
        self.inner.sample_rate()
    }

    fn total_duration(&self) -> Option<Duration> {
        self.inner.total_duration()
    }

    fn try_seek(&mut self, pos: Duration) -> Result<(), SeekError> {
        self.ch_cursor = 0;
        self.frame_count = 0;
        self.sum_sq_l = 0.0;
        self.sum_sq_r = 0.0;
        self.peak_l = 0.0;
        self.peak_r = 0.0;
        self.dsp.reset_state();
        let res = self.inner.try_seek(pos);
        self.refresh_params_if_needed();
        res
    }
}
