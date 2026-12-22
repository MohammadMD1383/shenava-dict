//! Resampler boundary cases and WAV decoding. No audio device is opened.

use std::fs;
use std::path::PathBuf;
use std::sync::atomic::{AtomicUsize, Ordering};

use dictate_audio::resample::{
    AudioConditioner, StreamingResampler, downmix_to_mono, read_wav_16k_mono, resample_linear,
    write_wav_16k_mono,
};
use dictate_core::DictateError;

struct TempWav(PathBuf);

impl TempWav {
    fn new() -> Self {
        static NEXT: AtomicUsize = AtomicUsize::new(0);
        Self(std::env::temp_dir().join(format!(
            "shenava_audio_{}_{}.wav",
            std::process::id(),
            NEXT.fetch_add(1, Ordering::Relaxed)
        )))
    }
}

impl Drop for TempWav {
    fn drop(&mut self) {
        let _ = fs::remove_file(&self.0);
    }
}

fn write_wav<S: hound::Sample + Copy>(
    channels: u16,
    sample_rate: u32,
    bits_per_sample: u16,
    sample_format: hound::SampleFormat,
    samples: &[S],
) -> TempWav {
    let wav = TempWav::new();
    let spec = hound::WavSpec {
        channels,
        sample_rate,
        bits_per_sample,
        sample_format,
    };
    let mut writer = hound::WavWriter::create(&wav.0, spec).unwrap();
    for &s in samples {
        writer.write_sample(s).unwrap();
    }
    writer.finalize().unwrap();
    wav
}

fn assert_close(actual: &[f32], expected: &[f32], tolerance: f32) {
    assert_eq!(actual.len(), expected.len(), "{actual:?}");
    for (a, e) in actual.iter().zip(expected) {
        assert!((a - e).abs() <= tolerance, "{actual:?} != {expected:?}");
    }
}

#[test]
fn downmix_passes_mono_through_and_drops_incomplete_frames() {
    let input = [0.1, 0.2, 0.3];
    assert_eq!(downmix_to_mono(&input, 0), input);
    assert_eq!(downmix_to_mono(&input, 1), input);
    assert_eq!(downmix_to_mono(&[1.0, 0.0, 0.5], 2), [0.5]);
    assert_eq!(downmix_to_mono(&[1.0, 1.0, 0.0, 0.0], 4), [0.5]);
    assert!(downmix_to_mono(&[1.0], 2).is_empty());
}

#[test]
fn degenerate_resample_inputs() {
    assert!(resample_linear(&[], 48_000, 16_000).is_empty());
    assert!(resample_linear(&[0.5], 0, 16_000).is_empty());
    assert!(resample_linear(&[0.5], 48_000, 0).is_empty());
    assert_eq!(resample_linear(&[0.5, -0.5], 16_000, 16_000), [0.5, -0.5]);
}

#[test]
fn one_second_resamples_to_one_second_at_common_rates() {
    for rate in [8_000, 11_025, 22_050, 32_000, 44_100, 48_000, 96_000] {
        let out = resample_linear(&vec![0.25; rate as usize], rate, 16_000);
        assert_eq!(out.len(), 16_000, "from {rate}");
        assert!(
            (out[8_000] - 0.25).abs() < 1e-4,
            "from {rate}: {}",
            out[8_000]
        );
    }
}

#[test]
fn single_sample_inputs_are_not_lost() {
    assert_close(&resample_linear(&[0.5], 8_000, 16_000), &[0.5, 0.5], 1e-6);
    assert_eq!(resample_linear(&[0.5], 48_000, 16_000).len(), 1);
}

#[test]
fn upsampling_interpolates_linearly() {
    let out = resample_linear(&[0.0, 0.2, 0.4], 8_000, 16_000);
    assert_close(&out, &[0.0, 0.1, 0.2, 0.3, 0.4, 0.4], 1e-6);
}

#[test]
fn upsampling_is_independent_of_chunking() {
    let input: Vec<f32> = (0..801).map(|i| (i as f32 * 0.05).sin()).collect();
    let whole = resample_linear(&input, 8_000, 16_000);

    let mut resampler = StreamingResampler::new(8_000, 16_000);
    let mut streamed = Vec::new();
    for chunk in input.chunks(7) {
        streamed.extend(resampler.process(chunk));
    }
    streamed.extend(resampler.finish());
    assert_close(&streamed, &whole, 1e-6);
}

#[test]
fn finish_is_empty_without_input_and_when_repeated() {
    for rate in [8_000, 16_000, 48_000] {
        let mut resampler = StreamingResampler::new(rate, 16_000);
        assert!(resampler.finish().is_empty(), "unused {rate}");
        resampler.process(&[0.1; 480]);
        resampler.finish();
        assert!(resampler.finish().is_empty(), "repeated {rate}");
    }
}

#[test]
fn conditioner_output_stays_within_the_limiter() {
    let mut loud: Vec<f32> = (0..3_200)
        .map(|i| if (i / 20) % 2 == 0 { 3.0 } else { -3.0 })
        .collect();
    AudioConditioner::new().process(&mut loud);
    assert!(loud.iter().all(|s| s.is_finite() && s.abs() <= 0.98));

    AudioConditioner::default().process(&mut []);
}

#[test]
fn conditioner_is_independent_of_subframe_aligned_chunking() {
    let input: Vec<f32> = (0..1_600).map(|i| 0.02 * (i as f32 * 0.2).sin()).collect();
    let mut whole = input.clone();
    AudioConditioner::new().process(&mut whole);

    let mut chunked = input;
    let mut conditioner = AudioConditioner::new();
    for chunk in chunked.chunks_mut(320) {
        conditioner.process(chunk);
    }
    assert_close(&chunked, &whole, 1e-6);
}

#[test]
fn written_wav_reads_back_and_clips_out_of_range_samples() {
    let wav = TempWav::new();
    write_wav_16k_mono(&wav.0, &[0.0, 0.5, -0.5, 2.0, -2.0]).unwrap();

    let spec = hound::WavReader::open(&wav.0).unwrap().spec();
    assert_eq!(
        (spec.channels, spec.sample_rate, spec.bits_per_sample),
        (1, 16_000, 16)
    );
    let read = read_wav_16k_mono(&wav.0).unwrap();
    assert_close(&read, &[0.0, 0.5, -0.5, 1.0, -1.0], 1e-4);
}

#[test]
fn reads_integer_bit_depths_at_full_scale() {
    use hound::SampleFormat::Int;

    let wav = write_wav(1, 16_000, 8, Int, &[0_i8, 127, -128]);
    assert_close(&read_wav_16k_mono(&wav.0).unwrap(), &[0.0, 1.0, -1.0], 1e-6);

    let wav = write_wav(1, 16_000, 24, Int, &[0_i32, 8_388_607, -8_388_608]);
    assert_close(&read_wav_16k_mono(&wav.0).unwrap(), &[0.0, 1.0, -1.0], 1e-6);

    let wav = write_wav(1, 16_000, 32, Int, &[0_i32, i32::MAX, i32::MIN]);
    assert_close(&read_wav_16k_mono(&wav.0).unwrap(), &[0.0, 1.0, -1.0], 1e-6);
}

#[test]
fn reads_float_stereo_and_converts_to_16k_mono() {
    let frames = 4_800;
    let samples: Vec<f32> = (0..frames).flat_map(|_| [0.6_f32, 0.2]).collect();
    let wav = write_wav(2, 48_000, 32, hound::SampleFormat::Float, &samples);

    let out = read_wav_16k_mono(&wav.0).unwrap();
    assert_eq!(out.len(), 1_600);
    assert!((out[800] - 0.4).abs() < 1e-4, "{}", out[800]);
}

#[test]
fn missing_or_corrupt_wav_is_an_audio_error() {
    let wav = TempWav::new();
    assert!(matches!(
        read_wav_16k_mono(&wav.0),
        Err(DictateError::Audio(_))
    ));
    fs::write(&wav.0, b"definitely not a RIFF file").unwrap();
    assert!(matches!(
        read_wav_16k_mono(&wav.0),
        Err(DictateError::Audio(_))
    ));
}
