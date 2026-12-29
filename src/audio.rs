use crate::dsp::{DspHandle, DspProcessor};
use rodio::source::SeekError;
use rodio::Source;
use std::f32::consts::TAU;
use std::fs::File;
use std::io::{BufReader, Read, Seek, SeekFrom};
use std::path::Path;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::mpsc::{self, Receiver, Sender, SyncSender};
use std::sync::{Arc, Mutex};
use std::thread;
use std::time::Duration;
use symphonia::core::audio::{AudioBufferRef, SampleBuffer, SignalSpec};
use symphonia::core::codecs::{Decoder as SymDecoder, DecoderOptions, CODEC_TYPE_NULL};
use symphonia::core::errors::Error as SymError;
use symphonia::core::formats::{FormatOptions, FormatReader, SeekMode, SeekTo, SeekedTo};
use symphonia::core::io::{MediaSource, MediaSourceStream};
use symphonia::core::meta::MetadataOptions;
use symphonia::core::probe::Hint;
use symphonia::core::units::Time;

const MAX_DECODE_RETRIES: usize = 64;

/// Wrapper `BufReader<File>` yang menyediakan `byte_len() -> Some(len)` untuk Symphonia.
/// Di `rodio 0.20`, `ReadSeekSource` bawaan mengembalikan `byte_len() == None`, sehingga
/// binary-search seek pada FLAC (`symphonia-bundle-flac`) selalu gagal (`Unseekable`).
struct BufferedFileMediaSource {
    reader: BufReader<File>,
    start_offset: u64,
    len: u64,
}

impl BufferedFileMediaSource {
    fn open(path: &Path, start_offset: u64) -> std::io::Result<Self> {
        let mut file = File::open(path)?;
        let raw_len = file.metadata()?.len();
        let clamped_offset = start_offset.min(raw_len);
        if clamped_offset > 0 {
            file.seek(SeekFrom::Start(clamped_offset))?;
        }
        Ok(Self {
            reader: BufReader::with_capacity(256 * 1024, file),
            start_offset: clamped_offset,
            len: raw_len.saturating_sub(clamped_offset),
        })
    }
}

impl Read for BufferedFileMediaSource {
    fn read(&mut self, buf: &mut [u8]) -> std::io::Result<usize> {
        self.reader.read(buf)
    }
}

impl Seek for BufferedFileMediaSource {
    fn seek(&mut self, pos: SeekFrom) -> std::io::Result<u64> {
        let target = match pos {
            SeekFrom::Start(p) => SeekFrom::Start(self.start_offset.saturating_add(p)),
            SeekFrom::Current(d) => SeekFrom::Current(d),
            SeekFrom::End(d) => {
                let end = (self.start_offset + self.len) as i64;
                let next = (end + d).max(self.start_offset as i64) as u64;
                SeekFrom::Start(next)
            }
        };
        let abs = self.reader.seek(target)?;
        Ok(abs.saturating_sub(self.start_offset))
    }
}

impl MediaSource for BufferedFileMediaSource {
    fn is_seekable(&self) -> bool {
        true
    }

    fn byte_len(&self) -> Option<u64> {
        Some(self.len)
    }
}

/// Dekoder Symphonia langsung dengan dukungan accurate seeking untuk FLAC, MP3, WAV, OGG, M4A, AAC, ALAC, AIFF.
pub struct SymphoniaFileSource {
    decoder: Box<dyn SymDecoder>,
    format: Box<dyn FormatReader>,
    track_id: u32,
    total_duration: Option<Duration>,
    buffer: SampleBuffer<i16>,
    spec: SignalSpec,
    sample_offset: usize,
}

impl SymphoniaFileSource {
    pub fn open(path: &Path) -> Result<Self, String> {
        let first_err = match Self::open_with_opts(path, true, true, 0) {
            Ok(s) => return Ok(s),
            Err(e) => e,
        };
        if let Ok(s) = Self::open_with_opts(path, false, false, 0) {
            return Ok(s);
        }
        // Fallback untuk MP3 dengan header korup / RIFF-WAV wrapper: cari sinkronisasi MPEG frame pertama
        if let Some(sync_off) = Self::find_mpeg_sync_offset(path) {
            if let Ok(s) = Self::open_with_opts(path, true, false, sync_off) {
                return Ok(s);
            }
        }
        Err(first_err)
    }

    /// Cari offset sinkronisasi MPEG audio frame pertama (melewati RIFF/ID3 korup/junk bytes)
    fn find_mpeg_sync_offset(path: &Path) -> Option<u64> {
        let mut f = File::open(path).ok()?;
        let mut buf = vec![0u8; 256 * 1024];
        let n = f.read(&mut buf).ok()?;
        if n < 8 {
            return None;
        }
        for i in 1..n.saturating_sub(4) {
            // MPEG frame sync: 11 bit 1 (0xFF, byte2 & 0xE0 == 0xE0), layer != 00, bitrate != 1111, sr != 11
            if buf[i] == 0xFF
                && (buf[i + 1] & 0xE0) == 0xE0
                && (buf[i + 1] & 0x06) != 0x00
                && (buf[i + 2] & 0xF0) != 0xF0
                && (buf[i + 2] & 0x0C) != 0x0C
            {
                return Some(i as u64);
            }
        }
        None
    }

    fn open_with_opts(
        path: &Path,
        use_hint: bool,
        enable_gapless: bool,
        start_offset: u64,
    ) -> Result<Self, String> {
        let media = BufferedFileMediaSource::open(path, start_offset)
            .map_err(|e| format!("Gagal membuka file: {e}"))?;
        let mss = MediaSourceStream::new(Box::new(media), Default::default());

        let mut hint = Hint::new();
        if use_hint {
            if let Some(ext) = path.extension().and_then(|e| e.to_str()) {
                hint.with_extension(&ext.to_lowercase());
            }
        }

        let format_opts = FormatOptions {
            enable_gapless,
            ..Default::default()
        };
        let probed = symphonia::default::get_probe()
            .format(&hint, mss, &format_opts, &MetadataOptions::default())
            .map_err(|e| format!("Format audio tidak didukung: {e}"))?;

        let mut format = probed.format;
        let codecs = symphonia::default::get_codecs();
        let dec_opts = DecoderOptions::default();

        // Pilih track pertama yang valid & didukung oleh dekoder (mengatasi MP4/M4A/MKV dengan track video/cover di indeks 0)
        let mut selected: Option<(u32, Option<Duration>, Box<dyn SymDecoder>)> = None;
        if let Some(dt) = format
            .default_track()
            .filter(|t| t.codec_params.codec != CODEC_TYPE_NULL)
        {
            if let Ok(dec) = codecs.make(&dt.codec_params, &dec_opts) {
                let dur = dt.codec_params.time_base.zip(dt.codec_params.n_frames).map(|(tb, frames)| {
                    let t = tb.calc_time(frames);
                    Duration::from_secs(t.seconds) + Duration::from_secs_f64(t.frac)
                });
                selected = Some((dt.id, dur, dec));
            }
        }
        if selected.is_none() {
            for t in format.tracks() {
                if t.codec_params.codec == CODEC_TYPE_NULL {
                    continue;
                }
                if let Ok(dec) = codecs.make(&t.codec_params, &dec_opts) {
                    let dur = t.codec_params.time_base.zip(t.codec_params.n_frames).map(|(tb, frames)| {
                        let tm = tb.calc_time(frames);
                        Duration::from_secs(tm.seconds) + Duration::from_secs_f64(tm.frac)
                    });
                    selected = Some((t.id, dur, dec));
                    break;
                }
            }
        }

        let (track_id, total_duration, mut decoder) =
            selected.ok_or_else(|| "Tidak ada stream audio yang didukung".to_string())?;

        let mut decode_errors = 0usize;
        let (spec, buffer) = loop {
            let packet = match format.next_packet() {
                Ok(p) => p,
                Err(e) => return Err(format!("Gagal membaca paket awal: {e}")),
            };
            if packet.track_id() != track_id {
                continue;
            }
            match decoder.decode(&packet) {
                Ok(decoded) => {
                    let spec = *decoded.spec();
                    let buf = Self::copy_to_i16_buffer(decoded, spec);
                    if !buf.samples().is_empty() {
                        break (spec, buf);
                    }
                }
                Err(SymError::DecodeError(_)) => {
                    decode_errors += 1;
                    if decode_errors > MAX_DECODE_RETRIES {
                        return Err("Terlalu banyak error dekoding pada awal file".to_string());
                    }
                }
                Err(SymError::ResetRequired) => {
                    decoder.reset();
                }
                Err(e) => return Err(format!("Error dekoding awal: {e}")),
            }
        };

        Ok(Self {
            decoder,
            format,
            track_id,
            total_duration,
            buffer,
            spec,
            sample_offset: 0,
        })
    }

    fn copy_to_i16_buffer(decoded: AudioBufferRef<'_>, spec: SignalSpec) -> SampleBuffer<i16> {
        let mut buf = SampleBuffer::<i16>::new(decoded.capacity() as u64, spec);
        buf.copy_interleaved_ref(decoded);
        buf
    }

    fn decode_next_packet(&mut self) -> bool {
        let mut errors = 0usize;
        loop {
            let packet = match self.format.next_packet() {
                Ok(p) => p,
                Err(_) => return false,
            };
            if packet.track_id() != self.track_id {
                continue;
            }
            match self.decoder.decode(&packet) {
                Ok(decoded) => {
                    let spec = *decoded.spec();
                    self.spec = spec;
                    if self.buffer.capacity() < decoded.capacity() * spec.channels.count() {
                        self.buffer = Self::copy_to_i16_buffer(decoded, spec);
                    } else {
                        self.buffer.copy_interleaved_ref(decoded);
                    }
                    self.sample_offset = 0;
                    if !self.buffer.samples().is_empty() {
                        return true;
                    }
                }
                Err(SymError::DecodeError(_)) => {
                    errors += 1;
                    if errors > MAX_DECODE_RETRIES {
                        return false;
                    }
                }
                Err(SymError::ResetRequired) => {
                    self.decoder.reset();
                }
                Err(_) => return false,
            }
        }
    }

    fn refine_after_seek(&mut self, seeked: SeekedTo) -> Result<(), SeekError> {
        self.decoder.reset();
        let ch = self.spec.channels.count().max(1);
        let mut samples_to_skip = seeked
            .required_ts
            .saturating_sub(seeked.actual_ts) as usize
            * ch;

        let mut errors = 0usize;
        loop {
            let packet = match self.format.next_packet() {
                Ok(p) => p,
                Err(_) => {
                    self.buffer.clear();
                    self.sample_offset = 0;
                    return Ok(());
                }
            };
            if packet.track_id() != self.track_id {
                continue;
            }
            match self.decoder.decode(&packet) {
                Ok(decoded) => {
                    let spec = *decoded.spec();
                    self.spec = spec;
                    self.buffer = Self::copy_to_i16_buffer(decoded, spec);
                    let len = self.buffer.samples().len();
                    if samples_to_skip >= len {
                        samples_to_skip -= len;
                        continue;
                    }
                    // Jaga kesejajaran frame stereo (kelipatan jumlah kanal)
                    self.sample_offset = (samples_to_skip / ch) * ch;
                    return Ok(());
                }
                Err(SymError::DecodeError(_)) => {
                    errors += 1;
                    if errors > MAX_DECODE_RETRIES {
                        return Err(SeekError::NotSupported {
                            underlying_source: "SymphoniaFileSource decode error during seek",
                        });
                    }
                }
                Err(SymError::ResetRequired) => {
                    self.decoder.reset();
                }
                Err(_) => {
                    self.buffer.clear();
                    self.sample_offset = 0;
                    return Ok(());
                }
            }
        }
    }
}

impl Iterator for SymphoniaFileSource {
    type Item = i16;

    #[inline]
    fn next(&mut self) -> Option<Self::Item> {
        if self.sample_offset >= self.buffer.samples().len() && !self.decode_next_packet() {
            return None;
        }
        let s = self.buffer.samples()[self.sample_offset];
        self.sample_offset += 1;
        Some(s)
    }
}

impl Source for SymphoniaFileSource {
    fn current_frame_len(&self) -> Option<usize> {
        let rem = self.buffer.samples().len().saturating_sub(self.sample_offset);
        if rem > 0 { Some(rem) } else { None }
    }

    fn channels(&self) -> u16 {
        self.spec.channels.count().max(1) as u16
    }

    fn sample_rate(&self) -> u32 {
        self.spec.rate.max(8000)
    }

    fn total_duration(&self) -> Option<Duration> {
        self.total_duration
    }

    fn try_seek(&mut self, pos: Duration) -> Result<(), SeekError> {
        let target = if let Some(dur) = self.total_duration {
            if pos >= dur.saturating_sub(Duration::from_millis(50)) {
                dur.saturating_sub(Duration::from_millis(50))
            } else {
                pos
            }
        } else {
            pos
        };

        let time = Time::from(target.as_secs_f64());
        let seeked = self
            .format
            .seek(
                SeekMode::Accurate,
                SeekTo::Time {
                    time,
                    track_id: Some(self.track_id),
                },
            )
            .or_else(|_| {
                self.format.seek(
                    SeekMode::Coarse,
                    SeekTo::Time {
                        time,
                        track_id: Some(self.track_id),
                    },
                )
            })
            .map_err(|_| SeekError::NotSupported {
                underlying_source: "SymphoniaFileSource format seek failed",
            })?;

        self.refine_after_seek(seeked)
    }
}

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
    fade_enabled: bool,
    fade_gain: f32,
    fade_step: f32,
    sum_sq_l: f32,
    sum_sq_r: f32,
    peak_l: f32,
    peak_r: f32,
    mono_buf: [f32; WINDOW_FRAMES],
    cur_l: f32,
}

impl MeterSource {
    #[cfg(test)]
    pub fn new<S>(inner: S, meter: AudioMeter, dsp_handle: DspHandle) -> Self
    where
        S: Source<Item = i16> + Send + 'static,
    {
        Self::new_with_fade(inner, meter, dsp_handle, true)
    }

    pub fn new_with_fade<S>(
        inner: S,
        meter: AudioMeter,
        dsp_handle: DspHandle,
        fade_enabled: bool,
    ) -> Self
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
        let fade_step = 1.0 / (sample_rate as f32 * 0.022).max(1.0);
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
            fade_enabled,
            fade_gain: if fade_enabled { 0.0 } else { 1.0 },
            fade_step,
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

        // Micro fade-in ~22 ms pada awal lagu & setelah seek untuk mencegah suara klik/pop di IEM
        let mut norm = if self.dsp.is_passthrough() {
            raw_sample as f32 * (1.0 / 32768.0)
        } else {
            let norm_in = raw_sample as f32 * (1.0 / 32768.0);
            self.dsp.process_sample(norm_in, ch_idx)
        };
        if self.fade_gain < 1.0 {
            norm *= self.fade_gain;
            if ch_idx == 0 {
                self.fade_gain = (self.fade_gain + self.fade_step).min(1.0);
            }
        }
        let out_sample = if self.dsp.is_passthrough() && self.fade_gain >= 1.0 {
            raw_sample
        } else {
            (norm * 32767.0).round().clamp(-32768.0, 32767.0) as i16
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
        self.fade_gain = if self.fade_enabled { 0.0 } else { 1.0 };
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
        assert_eq!(output.len(), input.len());
        // Setelah micro fade-in (~22ms = ~1940 sampel stereo), output bit-exact dengan input
        assert_eq!(&output[2500..], &input[2500..]);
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

        // Seek maju ke 1.0 detik (sampel ke-88,200); lewati micro fade-in ~22 ms (2500 sampel)
        metered
            .try_seek(Duration::from_secs(1))
            .expect("try_seek forward should succeed");
        let mut after_fwd = 0;
        for _ in 0..2501 {
            after_fwd = metered.next().expect("sample after forward seek");
        }
        assert_eq!(after_fwd, input[88_200 + 2500]);

        // Seek mundur ke 0.5 detik (sampel ke-44,100); lewati micro fade-in ~22 ms
        metered
            .try_seek(Duration::from_millis(500))
            .expect("try_seek backward should succeed");
        let mut after_bwd = 0;
        for _ in 0..2501 {
            after_bwd = metered.next().expect("sample after backward seek");
        }
        assert_eq!(after_bwd, input[44_100 + 2500]);
    }

    #[test]
    fn symphonia_file_source_end_to_end_seek_through_meter_and_sink() {
        // Buat file WAV stereo 2 detik valid di temp dir untuk menguji rantai penuh:
        // SymphoniaFileSource -> MeterSource -> rodio::Sink::try_seek
        let sr: u32 = 44100;
        let ch: u16 = 2;
        let num_frames: u32 = sr * 2;
        let data_bytes: u32 = num_frames * (ch as u32) * 2;
        let mut wav = Vec::with_capacity(44 + data_bytes as usize);
        wav.extend_from_slice(b"RIFF");
        wav.extend_from_slice(&(36 + data_bytes).to_le_bytes());
        wav.extend_from_slice(b"WAVEfmt ");
        wav.extend_from_slice(&16u32.to_le_bytes());
        wav.extend_from_slice(&1u16.to_le_bytes()); // PCM
        wav.extend_from_slice(&ch.to_le_bytes());
        wav.extend_from_slice(&sr.to_le_bytes());
        wav.extend_from_slice(&(sr * (ch as u32) * 2).to_le_bytes());
        wav.extend_from_slice(&(ch * 2).to_le_bytes());
        wav.extend_from_slice(&16u16.to_le_bytes());
        wav.extend_from_slice(b"data");
        wav.extend_from_slice(&data_bytes.to_le_bytes());
        for f in 0..num_frames {
            let v: i16 = if f < sr { 1000 } else { 12000 };
            wav.extend_from_slice(&v.to_le_bytes());
            wav.extend_from_slice(&v.to_le_bytes());
        }

        let tmp = std::env::temp_dir().join("ramp_test_seek.wav");
        std::fs::write(&tmp, &wav).expect("write temp wav");

        let src = SymphoniaFileSource::open(&tmp).expect("open wav via SymphoniaFileSource");
        let meter = AudioMeter::new();
        let dsp = DspHandle::new(DspConfig::default());
        let mut metered = MeterSource::new(src, meter, dsp);

        // Detik 0..1 berisi sampel 1000 (lewati micro fade-in ~22 ms)
        let mut s0 = 0;
        for _ in 0..2501 {
            s0 = metered.next().unwrap();
        }
        assert_eq!(s0, 1000);

        // Seek ke detik 1.2 -> harus langsung melompat ke sampel 12000!
        metered
            .try_seek(Duration::from_millis(1200))
            .expect("seek to 1.2s");
        let mut s1 = 0;
        for _ in 0..2501 {
            s1 = metered.next().unwrap();
        }
        assert_eq!(s1, 12000);

        // Seek mundur ke detik 0.2 -> kembali ke 1000!
        metered
            .try_seek(Duration::from_millis(200))
            .expect("seek back to 0.2s");
        let mut s2 = 0;
        for _ in 0..2501 {
            s2 = metered.next().unwrap();
        }
        assert_eq!(s2, 1000);

        drop(metered);
        let _ = std::fs::remove_file(&tmp);
    }

    #[test]
    fn buffered_meter_source_disables_fade_when_flag_false() {
        let input: Vec<i16> = (0..1024).map(|i| ((i * 37) % 20000 - 10000) as i16).collect();
        let src = SamplesBuffer::new(2, 44100, input.clone());
        let meter = AudioMeter::new();
        let dsp = DspHandle::new(DspConfig::default());
        let mut metered = MeterSource::new_with_fade(src, meter, dsp, false);

        assert_eq!(metered.next().expect("first sample"), input[0]);
        assert_eq!(metered.next().expect("second sample"), input[1]);

        metered
            .try_seek(Duration::from_millis(5))
            .expect("seek should succeed");
        let after = metered.next().expect("sample after seek");
        assert_ne!(after, 0, "first sample after seek must not be muted when fade disabled");
    }
}
