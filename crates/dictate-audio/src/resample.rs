use std::f64::consts::PI;
use std::path::Path;

use dictate_core::{DictateError, Result};

pub const TARGET_SAMPLE_RATE: u32 = 16_000;

pub fn downmix_to_mono(interleaved: &[f32], channels: usize) -> Vec<f32> {
    if channels <= 1 {
        return interleaved.to_vec();
    }
    let frames = interleaved.len() / channels;
    let mut out = Vec::with_capacity(frames);
    let inv = 1.0 / channels as f32;
    for frame in interleaved.chunks_exact(channels) {
        let sum: f32 = frame.iter().copied().sum();
        out.push(sum * inv);
    }
    out
}

/// Phase-continuous streaming resampler with Hann-windowed sinc anti-aliasing when downsampling.
///
/// Guarantees identical output whether audio is fed in one block or across arbitrary `drain_chunk()`
/// boundaries, preventing chunk-boundary clicks and aliasing noise in VAD / ASR.
pub struct StreamingResampler {
    from_rate: u32,
    to_rate: u32,
    step: f64,
    pos: f64,
    half_width: usize,
    cutoff: f64,
    buf: Vec<f32>,
    total_input: usize,
    total_output: usize,
}

impl StreamingResampler {
    pub fn new(from_rate: u32, to_rate: u32) -> Self {
        let step = if from_rate > 0 && to_rate > 0 {
            from_rate as f64 / to_rate as f64
        } else {
            1.0
        };
        let downsampling = from_rate > to_rate && to_rate > 0;
        let half_width = if downsampling {
            (4.0 * step).ceil().clamp(4.0, 32.0) as usize
        } else {
            1
        };
        let cutoff = if downsampling { 0.45 / step } else { 0.5 };
        let mut buf = Vec::with_capacity(half_width + 4096);
        let pos = if downsampling {
            buf.resize(half_width, 0.0);
            half_width as f64
        } else {
            0.0
        };

        Self {
            from_rate,
            to_rate,
            step,
            pos,
            half_width,
            cutoff,
            buf,
            total_input: 0,
            total_output: 0,
        }
    }

    pub fn process(&mut self, input: &[f32]) -> Vec<f32> {
        if input.is_empty() || self.from_rate == 0 || self.to_rate == 0 {
            return Vec::new();
        }
        if self.from_rate == self.to_rate {
            self.total_input += input.len();
            self.total_output += input.len();
            return input.to_vec();
        }

        self.total_input += input.len();
        self.buf.extend_from_slice(input);
        self.drain_ready(false)
    }

    /// Flushes remaining samples in the filter delay line at the end of a recording.
    pub fn finish(&mut self) -> Vec<f32> {
        if self.from_rate == 0
            || self.to_rate == 0
            || self.from_rate == self.to_rate
            || self.total_input == 0
        {
            return Vec::new();
        }
        let target_total = ((self.total_input as u64 * self.to_rate as u64) / self.from_rate as u64)
            .max(1) as usize;
        if self.total_output >= target_total {
            return Vec::new();
        }
        let pad_val = self.buf.last().copied().unwrap_or(0.0);
        let pad_len = self.half_width + (self.step.ceil() as usize) + 2;
        self.buf.resize(self.buf.len() + pad_len, pad_val);
        let mut out = self.drain_ready(true);
        let remaining = target_total.saturating_sub(self.total_output - out.len());
        if out.len() > remaining {
            self.total_output -= out.len() - remaining;
            out.truncate(remaining);
        }
        out
    }

    fn drain_ready(&mut self, flushing: bool) -> Vec<f32> {
        let est = ((self.buf.len() as f64) / self.step).ceil() as usize + 4;
        let mut out = Vec::with_capacity(est);

        if self.from_rate > self.to_rate {
            let hw = self.half_width;
            let hw_f = hw as f64;
            let limit = self.buf.len() as f64 - hw_f;
            while self.pos < limit {
                let center = self.pos.floor() as isize;
                let lo = (center - hw as isize).max(0) as usize;
                let hi = (center + hw as isize).min(self.buf.len() as isize - 1) as usize;
                let mut sum = 0.0_f64;
                let mut w_sum = 0.0_f64;
                for (k, &sample) in self.buf[lo..=hi].iter().enumerate() {
                    let idx = lo + k;
                    let x = idx as f64 - self.pos;
                    let u = x / hw_f;
                    if u.abs() >= 1.0 {
                        continue;
                    }
                    let t = 2.0 * self.cutoff * x;
                    let sinc = if t.abs() < 1e-9 {
                        1.0
                    } else {
                        (PI * t).sin() / (PI * t)
                    };
                    let win = 0.5 * (1.0 + (PI * u).cos());
                    let w = sinc * win;
                    sum += sample as f64 * w;
                    w_sum += w;
                }
                let val = if w_sum.abs() > 1e-12 {
                    (sum / w_sum) as f32
                } else {
                    0.0
                };
                out.push(val);
                self.pos += self.step;
            }
            if !flushing {
                let keep_from = (self.pos.floor() as usize).saturating_sub(hw);
                if keep_from > 0 {
                    self.buf.drain(..keep_from);
                    self.pos -= keep_from as f64;
                }
            }
        } else {
            // Upsampling: continuous linear interpolation
            let limit = self.buf.len().saturating_sub(1) as f64;
            while self.pos < limit {
                let idx = self.pos as usize;
                let frac = (self.pos - idx as f64) as f32;
                let s0 = self.buf[idx];
                let s1 = self.buf[idx + 1];
                out.push(s0 + (s1 - s0) * frac);
                self.pos += self.step;
            }
            if !flushing {
                let keep_from = self.pos.floor() as usize;
                if keep_from > 0 {
                    self.buf.drain(..keep_from);
                    self.pos -= keep_from as f64;
                }
            }
        }

        self.total_output += out.len();
        out
    }
}

/// Lightweight streaming speech conditioner (DC-blocking high-pass filter + noise-gated slow AGC).
///
/// Removes microphone DC bias and sub-audible rumble, and gently boosts quiet speech (up to +12 dB)
/// so Silero VAD does not drop softer mid-paragraph phrases, while never amplifying room noise.
pub struct AudioConditioner {
    prev_x: f32,
    prev_y: f32,
    gain: f32,
}

impl Default for AudioConditioner {
    fn default() -> Self {
        Self::new()
    }
}

impl AudioConditioner {
    pub fn new() -> Self {
        Self {
            prev_x: 0.0,
            prev_y: 0.0,
            gain: 1.0,
        }
    }

    pub fn process(&mut self, samples: &mut [f32]) {
        const DC_R: f32 = 0.990; // ~25.5 Hz high-pass at 16 kHz
        const SUBFRAME: usize = 160; // 10 ms at 16 kHz
        const SPEECH_RMS_FLOOR: f32 = 0.005; // -46 dBFS
        const TARGET_RMS: f32 = 0.09; // -21 dBFS
        const MAX_GAIN: f32 = 4.0; // +12 dB max boost
        const PEAK_CEIL: f32 = 0.95;

        // 1. DC-blocking high-pass filter
        for s in samples.iter_mut() {
            let x = *s;
            let y = x - self.prev_x + DC_R * self.prev_y;
            self.prev_x = x;
            self.prev_y = y;
            *s = y;
        }

        // 2. Noise-gated slow AGC + peak safety limiter
        for frame in samples.chunks_mut(SUBFRAME) {
            if frame.is_empty() {
                continue;
            }
            let sum_sq: f32 = frame.iter().map(|&s| s * s).sum();
            let rms = (sum_sq / frame.len() as f32).sqrt();

            if rms >= SPEECH_RMS_FLOOR {
                let desired = (TARGET_RMS / rms).clamp(1.0, MAX_GAIN);
                let alpha = if desired < self.gain { 0.25 } else { 0.06 };
                self.gain += (desired - self.gain) * alpha;
            } else {
                // Never boost silence; relax very slowly back toward unity gain.
                self.gain += (1.0 - self.gain) * 0.005;
            }

            for s in frame.iter_mut() {
                let abs = s.abs();
                if abs * self.gain > PEAK_CEIL && abs > 1e-6 {
                    self.gain = (PEAK_CEIL / abs).clamp(0.25, MAX_GAIN);
                }
                *s = (*s * self.gain).clamp(-0.98, 0.98);
            }
        }
    }
}

pub fn resample_linear(input: &[f32], from_rate: u32, to_rate: u32) -> Vec<f32> {
    if input.is_empty() || from_rate == 0 || to_rate == 0 {
        return Vec::new();
    }
    if from_rate == to_rate {
        return input.to_vec();
    }
    let mut r = StreamingResampler::new(from_rate, to_rate);
    let mut out = r.process(input);
    out.extend(r.finish());
    out
}

pub fn read_wav_16k_mono(path: &Path) -> Result<Vec<f32>> {
    let mut reader = hound::WavReader::open(path)
        .map_err(|e| DictateError::Audio(format!("failed to open WAV {}: {e}", path.display())))?;
    let spec = reader.spec();
    let channels = spec.channels as usize;

    let samples: Vec<f32> = match spec.sample_format {
        hound::SampleFormat::Float => reader
            .samples::<f32>()
            .collect::<std::result::Result<Vec<_>, _>>()
            .map_err(|e| DictateError::Audio(format!("WAV decode error: {e}")))?,
        hound::SampleFormat::Int => {
            let max_val = ((1_i64 << (spec.bits_per_sample - 1)) - 1) as f32;
            reader
                .samples::<i32>()
                .map(|s| s.map(|v| (v as f32 / max_val).clamp(-1.0, 1.0)))
                .collect::<std::result::Result<Vec<_>, _>>()
                .map_err(|e| DictateError::Audio(format!("WAV decode error: {e}")))?
        }
    };

    let mono = downmix_to_mono(&samples, channels);
    Ok(resample_linear(&mono, spec.sample_rate, TARGET_SAMPLE_RATE))
}

pub fn write_wav_16k_mono(path: &Path, samples: &[f32]) -> Result<()> {
    let spec = hound::WavSpec {
        channels: 1,
        sample_rate: TARGET_SAMPLE_RATE,
        bits_per_sample: 16,
        sample_format: hound::SampleFormat::Int,
    };
    let mut writer = hound::WavWriter::create(path, spec).map_err(|e| {
        DictateError::Audio(format!("failed to create WAV {}: {e}", path.display()))
    })?;
    for &s in samples {
        let v = (s.clamp(-1.0, 1.0) * i16::MAX as f32) as i16;
        writer
            .write_sample(v)
            .map_err(|e| DictateError::Audio(format!("WAV write error: {e}")))?;
    }
    writer
        .finalize()
        .map_err(|e| DictateError::Audio(format!("WAV finalize error: {e}")))?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn downmixes_stereo_to_mono() {
        let stereo = vec![1.0, 0.0, 0.5, 0.5, -1.0, 1.0];
        let mono = downmix_to_mono(&stereo, 2);
        assert_eq!(mono, vec![0.5, 0.5, 0.0]);
    }

    #[test]
    fn resamples_48k_to_16k_exact_length() {
        let input = vec![0.25_f32; 48_000];
        let out = resample_linear(&input, 48_000, 16_000);
        assert_eq!(out.len(), 16_000);
        // Middle sample should preserve exact DC amplitude
        assert!((out[8_000] - 0.25).abs() < 1e-4);
    }

    #[test]
    fn streaming_resampler_matches_one_shot_across_arbitrary_chunks() {
        // 44.1 kHz -> 16 kHz sine wave at 440 Hz
        let n = 44_100;
        let input: Vec<f32> = (0..n)
            .map(|i| (2.0 * PI * 440.0 * i as f64 / 44_100.0).sin() as f32)
            .collect();
        let whole = resample_linear(&input, 44_100, 16_000);

        let mut sr = StreamingResampler::new(44_100, 16_000);
        let mut streamed = Vec::new();
        for chunk in input.chunks(1373) {
            streamed.extend(sr.process(chunk));
        }
        streamed.extend(sr.finish());

        assert_eq!(streamed.len(), whole.len());
        let max_err = streamed
            .iter()
            .zip(&whole)
            .map(|(a, b)| (a - b).abs())
            .fold(0.0_f32, f32::max);
        assert!(max_err < 1e-6, "streaming vs whole max error: {max_err}");
    }

    #[test]
    fn downsampler_attenuates_high_frequency_aliasing() {
        // 16 kHz sine at 48 kHz sample rate (would alias to 0 Hz / DC with naive decimation!)
        let input: Vec<f32> = (0..48_000)
            .map(|i| (2.0 * PI * 15_500.0 * i as f64 / 48_000.0).sin() as f32)
            .collect();
        let out = resample_linear(&input, 48_000, 16_000);
        // Inspect steady-state interior away from edges
        let rms = (out[500..15_500].iter().map(|&s| s * s).sum::<f32>() / 15_000.0).sqrt();
        assert!(
            rms < 0.02,
            "expected strong anti-aliasing attenuation, got rms={rms}"
        );
    }

    #[test]
    fn conditioner_removes_dc_boosts_quiet_speech_and_ignores_silence() {
        // Quiet 300 Hz speech tone (RMS ~0.015) with DC offset 0.2
        let mut quiet_speech: Vec<f32> = (0..16_000)
            .map(|i| 0.2 + 0.02 * (2.0 * PI * 300.0 * i as f64 / 16_000.0).sin() as f32)
            .collect();
        let mut cond = AudioConditioner::new();
        cond.process(&mut quiet_speech);

        let tail = &quiet_speech[8_000..];
        let mean: f32 = tail.iter().copied().sum::<f32>() / tail.len() as f32;
        let rms = (tail.iter().map(|&s| s * s).sum::<f32>() / tail.len() as f32).sqrt();
        assert!(mean.abs() < 0.005, "DC offset not removed: mean={mean}");
        assert!(rms > 0.04, "quiet speech should be boosted, got rms={rms}");

        // Pure quiet room hiss (RMS ~0.001) must NOT be amplified
        let mut quiet_noise: Vec<f32> = (0..8_000)
            .map(|i| if i % 2 == 0 { 0.001 } else { -0.001 })
            .collect();
        let mut cond2 = AudioConditioner::new();
        cond2.process(&mut quiet_noise);
        let noise_peak = quiet_noise.iter().map(|s| s.abs()).fold(0.0_f32, f32::max);
        assert!(
            noise_peak <= 0.003,
            "noise should not be boosted: peak={noise_peak}"
        );
    }
}
