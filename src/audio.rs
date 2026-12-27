use crate::dsp::{DspHandle, DspProcessor};
use rodio::source::SeekError;
use rodio::Source;
use std::f32::consts::TAU;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::mpsc::{self, Receiver, Sender, SyncSender};
use std::sync::{Arc, Mutex};
use std::thread;
use std::time::Duration;

pub const SPECTRUM_BANDS: usize = 16;

// Frekuensi tengah logaritmik 16-band untuk spectrum analyzer RAMP (55 Hz - 14.5 kHz)
const BAND_FREQS: [f32; SPECTRUM_BANDS] = [
    55.0, 90.0, 140.0, 220.0, 340.0, 520.0, 780.0, 1150.0, 1700.0, 2400.0, 3400.0, 4800.0,
    6600.0, 8800.0, 11500.0, 14500.0,
];

const WINDOW_FRAMES: usize = 512;

/// Ukuran chunk & kedalaman buffer dekoder latar belakang (~370 ms @ 44.1 kHz stereo)
/// agar callback audio WASAPI/CPAL tidak pernah menunggu I/O disk atau dekoding FLAC/MP3.
const CHUNK_SAMPLES: usize = 2048;
const BUFFER_CHUNKS: usize = 16;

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

/// Data PCM mentah ringan yang dikirim dari audio thread (tanpa evaluasi Goertzel di audio thread!)
#[derive(Clone, Copy)]
struct RawMeterFrame {
    left_rms: f32,
    right_rms: f32,
    left_peak: f32,
    right_peak: f32,
    sample_rate: f32,
    frame_count: usize,
    mono_buf: [f32; WINDOW_FRAMES],
}

impl Default for RawMeterFrame {
    fn default() -> Self {
        Self {
            left_rms: 0.0,
            right_rms: 0.0,
            left_peak: 0.0,
            right_peak: 0.0,
            sample_rate: 44100.0,
            frame_count: 0,
            mono_buf: [0.0; WINDOW_FRAMES],
        }
    }
}

/// Shared lock-free-friendly telemetry handle antara audio thread & UI thread.
/// Evaluasi Goertzel 16-band dipindahkan ke UI thread (hanya dihitung saat spectrum tampil),
/// sehingga audio callback benar-benar ringan & anti-stutter.
#[derive(Clone, Default)]
pub struct AudioMeter {
    inner: Arc<Mutex<RawMeterFrame>>,
}

impl AudioMeter {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn snapshot(&self, compute_spectrum: bool) -> MeterSnapshot {
        let raw = self.inner.lock().map(|g| *g).unwrap_or_default();
        let mut bands = [0.0_f32; SPECTRUM_BANDS];

        if compute_spectrum && raw.frame_count > 16 {
            let n = raw.frame_count.min(WINDOW_FRAMES);
            let sr = raw.sample_rate.max(8000.0);
            let inv_n = 2.0 / n as f32;

            for (b, &freq) in BAND_FREQS.iter().enumerate() {
                let clamped = freq.min(sr * 0.45);
                let coeff = 2.0 * (TAU * clamped / sr).cos();
                let mut s1 = 0.0_f32;
                let mut s2 = 0.0_f32;
                for i in 0..n {
                    let s0 = raw.mono_buf[i] + coeff * s1 - s2;
                    s2 = s1;
                    s1 = s0;
                }
                let power = (s1 * s1 + s2 * s2 - coeff * s1 * s2).max(0.0);
                let mag = power.sqrt() * inv_n;
                let tilt = 1.0 + (b as f32 * 0.14);
                bands[b] = ((mag * tilt * 6.5).ln_1p() / 2.2).clamp(0.0, 1.0);
            }
        }

        MeterSnapshot {
            left_rms: raw.left_rms,
            right_rms: raw.right_rms,
            left_peak: raw.left_peak,
            right_peak: raw.right_peak,
            bands,
        }
    }

    pub fn reset(&self) {
        if let Ok(mut g) = self.inner.lock() {
            *g = RawMeterFrame::default();
        }
    }

    fn update_raw(&self, frame: RawMeterFrame) {
        // Gunakan try_lock agar audio thread TIDAK PERNAH terblokir oleh UI thread
        if let Ok(mut g) = self.inner.try_lock() {
            *g = frame;
        }
    }
}

struct AudioChunk {
    generation: u64,
    channels: u16,
    sample_rate: u32,
    samples: Vec<i16>,
}

struct SeekRequest {
    pos: Duration,
    generation: u64,
    ack: Sender<Result<(u16, u32), SeekError>>,
}

/// Wrapper `rodio::Source` anti-stutter:
/// - Menjalankan dekoding FLAC/MP3/WAV/OGG & I/O disk di thread latar belakang dengan buffer ~370 ms
///   dan daur ulang memori chunk (zero-allocation saat playback stabil).
/// - Menerapkan DSP 10-Band EQ real-time dengan fast-path passthrough saat bypass.
/// - Mengirim sampel mentah ringan ke `AudioMeter` tanpa membebani audio callback dengan FFT/Goertzel.
pub struct MeterSource {
    data_rx: Receiver<AudioChunk>,
    recycle_tx: SyncSender<Vec<i16>>,
    seek_slot: Arc<Mutex<Option<SeekRequest>>>,
    stop_flag: Arc<AtomicBool>,
    generation: Arc<AtomicU64>,
    cur_gen: u64,

    cur_chunk: Vec<i16>,
    cur_pos: usize,
    finished: bool,

    meter: AudioMeter,
    dsp: DspProcessor,
    sync_counter: usize,
    channels: u16,
    sample_rate: u32,
    total_duration: Option<Duration>,

    ch_cursor: usize,
    frame_count: usize,
    sum_sq_l: f32,
    sum_sq_r: f32,
    peak_l: f32,
    peak_r: f32,
    mono_buf: [f32; WINDOW_FRAMES],
    cur_l: f32,
}

impl MeterSource {
    pub fn new<S>(inner: S, meter: AudioMeter, dsp_handle: DspHandle) -> Self
    where
        S: Source<Item = i16> + Send + 'static,
    {
        let channels = inner.channels().max(1);
        let sample_rate = inner.sample_rate().max(8000);
        let total_duration = inner.total_duration();

        let (data_tx, data_rx) = mpsc::sync_channel::<AudioChunk>(BUFFER_CHUNKS);
        let (recycle_tx, recycle_rx) = mpsc::sync_channel::<Vec<i16>>(BUFFER_CHUNKS + 2);
        let seek_slot: Arc<Mutex<Option<SeekRequest>>> = Arc::new(Mutex::new(None));
        let stop_flag = Arc::new(AtomicBool::new(false));
        let generation = Arc::new(AtomicU64::new(0));

        // Pre-alokasi pool chunk agar playback berjalan tanpa alokasi heap berulang
        for _ in 0..BUFFER_CHUNKS {
            let _ = recycle_tx.try_send(Vec::with_capacity(CHUNK_SAMPLES));
        }

        let seek_bg = seek_slot.clone();
        let stop_bg = stop_flag.clone();
        let gen_bg = generation.clone();

        thread::spawn(move || {
            let mut src = inner;
            let mut active_gen = 0_u64;
            let mut eof = false;

            loop {
                if stop_bg.load(Ordering::Relaxed) {
                    break;
                }

                // Cek permintaan seek lebih dulu
                if let Ok(mut guard) = seek_bg.lock() {
                    if let Some(req) = guard.take() {
                        drop(guard);
                        let res = src
                            .try_seek(req.pos)
                            .map(|()| (src.channels().max(1), src.sample_rate().max(8000)));
                        active_gen = req.generation;
                        eof = false;
                        let _ = req.ack.send(res);
                        continue;
                    }
                }

                if eof {
                    // Tunggu singkat jika user masih mungkin menggeser seek bar sebelum track selesai
                    thread::sleep(Duration::from_millis(8));
                    continue;
                }

                let mut buf = recycle_rx
                    .try_recv()
                    .unwrap_or_else(|_| Vec::with_capacity(CHUNK_SAMPLES));
                buf.clear();

                let cur_ch = src.channels().max(1);
                let cur_sr = src.sample_rate().max(8000);
                let frames_per_chunk = (CHUNK_SAMPLES / cur_ch as usize).max(1);

                'fill: for _ in 0..frames_per_chunk {
                    // Interupsi hanya di batas frame penuh agar kanal L/R selalu sejajar (channel 0)
                    if gen_bg.load(Ordering::Acquire) != active_gen
                        || stop_bg.load(Ordering::Relaxed)
                    {
                        break;
                    }
                    for _ in 0..cur_ch {
                        match src.next() {
                            Some(s) => buf.push(s),
                            None => {
                                eof = true;
                                break 'fill;
                            }
                        }
                    }
                }

                if stop_bg.load(Ordering::Relaxed) {
                    break;
                }
                if gen_bg.load(Ordering::Acquire) != active_gen {
                    continue;
                }

                let chunk = AudioChunk {
                    generation: active_gen,
                    channels: cur_ch,
                    sample_rate: cur_sr,
                    samples: buf,
                };

                if data_tx.send(chunk).is_err() {
                    break;
                }

                if eof {
                    // Kirim penanda EOF (chunk kosong) agar rodio tahu track telah selesai
                    let _ = data_tx.send(AudioChunk {
                        generation: active_gen,
                        channels: cur_ch,
                        sample_rate: cur_sr,
                        samples: Vec::new(),
                    });
                }
            }
        });

        let dsp = DspProcessor::new(dsp_handle, sample_rate as f32);
        let mut me = Self {
            data_rx,
            recycle_tx,
            seek_slot,
            stop_flag,
            generation,
            cur_gen: 0,
            cur_chunk: Vec::new(),
            cur_pos: 0,
            finished: false,
            meter,
            dsp,
            sync_counter: 0,
            channels,
            sample_rate,
            total_duration,
            ch_cursor: 0,
            frame_count: 0,
            sum_sq_l: 0.0,
            sum_sq_r: 0.0,
            peak_l: 0.0,
            peak_r: 0.0,
            mono_buf: [0.0; WINDOW_FRAMES],
            cur_l: 0.0,
        };

        // Pre-roll cepat 1 chunk pertama (maks 40ms) agar awal lagu langsung mulus tanpa klik
        if let Ok(first) = me.data_rx.recv_timeout(Duration::from_millis(40)) {
            if first.samples.is_empty() {
                me.finished = true;
            } else {
                me.channels = first.channels;
                me.sample_rate = first.sample_rate;
                me.cur_chunk = first.samples;
                me.cur_pos = 0;
            }
        }

        me
    }

    fn flush_window(&mut self) {
        let n = self.frame_count.max(1) as f32;
        let rms_l = (self.sum_sq_l / n).sqrt().clamp(0.0, 1.0);
        let rms_r = (self.sum_sq_r / n).sqrt().clamp(0.0, 1.0);

        self.meter.update_raw(RawMeterFrame {
            left_rms: rms_l,
            right_rms: rms_r,
            left_peak: self.peak_l.clamp(0.0, 1.0),
            right_peak: self.peak_r.clamp(0.0, 1.0),
            sample_rate: self.sample_rate as f32,
            frame_count: self.frame_count,
            mono_buf: self.mono_buf,
        });

        self.frame_count = 0;
        self.sum_sq_l = 0.0;
        self.sum_sq_r = 0.0;
        self.peak_l = 0.0;
        self.peak_r = 0.0;
    }

    #[inline]
    fn pull_next_raw(&mut self) -> Option<i16> {
        if self.cur_pos < self.cur_chunk.len() {
            let s = self.cur_chunk[self.cur_pos];
            self.cur_pos += 1;
            return Some(s);
        }
        if self.finished {
            return None;
        }

        // Kembalikan buffer lama ke pool dekoder agar zero-allocation
        let old = std::mem::take(&mut self.cur_chunk);
        if old.capacity() >= CHUNK_SAMPLES {
            let _ = self.recycle_tx.try_send(old);
        }

        loop {
            let Ok(chunk) = self.data_rx.recv() else {
                self.finished = true;
                return None;
            };
            if chunk.generation != self.cur_gen {
                if chunk.samples.capacity() >= CHUNK_SAMPLES {
                    let _ = self.recycle_tx.try_send(chunk.samples);
                }
                continue;
            }
            if chunk.samples.is_empty() {
                self.finished = true;
                return None;
            }
            if chunk.channels != self.channels || chunk.sample_rate != self.sample_rate {
                self.channels = chunk.channels;
                self.sample_rate = chunk.sample_rate;
                self.dsp.set_sample_rate(chunk.sample_rate as f32);
            }
            self.cur_chunk = chunk.samples;
            self.cur_pos = 1;
            return Some(self.cur_chunk[0]);
        }
    }
}

impl Drop for MeterSource {
    fn drop(&mut self) {
        self.stop_flag.store(true, Ordering::Release);
    }
}

impl Iterator for MeterSource {
    type Item = i16;

    #[inline]
    fn next(&mut self) -> Option<Self::Item> {
        let raw_sample = self.pull_next_raw()?;

        if self.sync_counter == 0 {
            self.dsp.sync_if_changed();
        }
        self.sync_counter = (self.sync_counter + 1) & 127;

        let ch_count = self.channels as usize;
        let ch_idx = if ch_count == 1 { 0 } else { self.ch_cursor };

        let (norm, out_sample) = if self.dsp.is_passthrough() {
            (raw_sample as f32 * (1.0 / 32768.0), raw_sample)
        } else {
            let norm_in = raw_sample as f32 * (1.0 / 32768.0);
            let processed = self.dsp.process_sample(norm_in, ch_idx);
            let out = (processed * 32767.0).round().clamp(-32768.0, 32767.0) as i16;
            (processed, out)
        };

        let abs_v = norm.abs();

        if ch_count == 1 {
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
            if self.ch_cursor >= ch_count {
                self.ch_cursor = 0;
            }
        }

        Some(out_sample)
    }
}

impl Source for MeterSource {
    fn current_frame_len(&self) -> Option<usize> {
        None
    }

    fn channels(&self) -> u16 {
        self.channels
    }

    fn sample_rate(&self) -> u32 {
        self.sample_rate
    }

    fn total_duration(&self) -> Option<Duration> {
        self.total_duration
    }

    fn try_seek(&mut self, pos: Duration) -> Result<(), SeekError> {
        let next_gen = self.generation.fetch_add(1, Ordering::AcqRel) + 1;
        self.cur_gen = next_gen;
        self.cur_chunk.clear();
        self.cur_pos = 0;
        self.finished = false;
        self.ch_cursor = 0;
        self.frame_count = 0;
        self.sum_sq_l = 0.0;
        self.sum_sq_r = 0.0;
        self.peak_l = 0.0;
        self.peak_r = 0.0;
        self.dsp.reset_state();

        let (ack_tx, ack_rx) = mpsc::channel();
        if let Ok(mut guard) = self.seek_slot.lock() {
            *guard = Some(SeekRequest {
                pos,
                generation: next_gen,
                ack: ack_tx,
            });
        }

        // Tunggu konfirmasi seek sambil mengosongkan HANYA chunk lama (generation != next_gen)
        // agar dekoder yang mungkin sedang penuh langsung bangun, tanpa pernah membuang chunk baru!
        let deadline = std::time::Instant::now() + Duration::from_secs(2);
        let seek_result = loop {
            if let Ok(res) = ack_rx.try_recv() {
                break Some(res);
            }
            if self.cur_chunk.is_empty() && !self.finished {
                if let Ok(chunk) = self.data_rx.try_recv() {
                    if chunk.generation == next_gen {
                        if chunk.samples.is_empty() {
                            self.finished = true;
                        } else {
                            self.channels = chunk.channels;
                            self.sample_rate = chunk.sample_rate;
                            self.cur_chunk = chunk.samples;
                            self.cur_pos = 0;
                        }
                    } else if chunk.samples.capacity() >= CHUNK_SAMPLES {
                        let _ = self.recycle_tx.try_send(chunk.samples);
                    }
                    continue;
                }
            }
            if std::time::Instant::now() >= deadline {
                break None;
            }
            thread::sleep(Duration::from_millis(1));
        };

        match seek_result {
            Some(Ok((ch, sr))) => {
                self.channels = ch;
                self.sample_rate = sr;
                self.dsp.set_sample_rate(sr as f32);
                Ok(())
            }
            Some(Err(e)) => Err(e),
            None => Err(SeekError::NotSupported {
                underlying_source: "MeterSource buffered decoder timeout",
            }),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::dsp::DspConfig;
    use rodio::buffer::SamplesBuffer;

    #[test]
    fn buffered_meter_source_preserves_samples_in_passthrough() {
        let input: Vec<i16> = (0..5000).map(|i| ((i * 13) % 10000) as i16).collect();
        let src = SamplesBuffer::new(2, 44100, input.clone());
        let meter = AudioMeter::new();
        let dsp = DspHandle::new(DspConfig::default());
        let metered = MeterSource::new(src, meter.clone(), dsp);
        let output: Vec<i16> = metered.collect();
        assert_eq!(output, input);
        let snap = meter.snapshot(true);
        assert!(snap.left_rms > 0.0);
    }

    #[test]
    fn buffered_meter_source_try_seek_works_when_buffer_full() {
        // 2 detik stereo @ 44.1kHz (176,400 sampel > kapasitas buffer 32,768 sampel)
        let input: Vec<i16> = (0..176_400).map(|i| (i % 30000) as i16).collect();
        let src = SamplesBuffer::new(2, 44100, input.clone());
        let meter = AudioMeter::new();
        let dsp = DspHandle::new(DspConfig::default());
        let mut metered = MeterSource::new(src, meter, dsp);

        // Biarkan thread dekoder mengisi penuh 16 chunk
        thread::sleep(Duration::from_millis(25));

        // Seek maju ke 1.0 detik (sampel ke-88,200)
        metered
            .try_seek(Duration::from_secs(1))
            .expect("try_seek forward should succeed");
        let after_fwd = metered.next().expect("sample after forward seek");
        assert_eq!(after_fwd, input[88_200]);

        // Seek mundur ke 0.5 detik (sampel ke-44,100)
        metered
            .try_seek(Duration::from_millis(500))
            .expect("try_seek backward should succeed");
        let after_bwd = metered.next().expect("sample after backward seek");
        assert_eq!(after_bwd, input[44_100]);
    }
}
