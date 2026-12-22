pub mod resample;

use std::sync::mpsc::{self, Sender};
use std::sync::{Arc, Mutex};
use std::thread::JoinHandle;

use cpal::traits::{DeviceTrait, HostTrait, StreamTrait};
use cpal::{Device, SampleFormat, Stream, StreamConfig};
use dictate_core::{AudioCapture, AudioDeviceInfo, DictateError, Result};

use crate::resample::{
    AudioConditioner, StreamingResampler, TARGET_SAMPLE_RATE, downmix_to_mono,
};

enum Cmd {
    Start(Sender<Result<()>>),
    Drain(Sender<Result<Vec<f32>>>),
    Stop(Sender<Result<Vec<f32>>>),
    DeviceInfo(Sender<Result<AudioDeviceInfo>>),
    Shutdown,
}

/// Cross-platform audio capture using `cpal`.
///
/// Manages `cpal::Stream` on a dedicated worker thread so `CpalAudioCapture`
/// implements `Send` on all platforms (even where `cpal::Stream` is `!Send`).
/// The microphone stream is ONLY open between `start()` and `stop()`.
pub struct CpalAudioCapture {
    tx: Sender<Cmd>,
    worker: Option<JoinHandle<()>>,
}

impl CpalAudioCapture {
    pub fn new(device_filter: String) -> Result<Self> {
        let (tx, rx) = mpsc::channel::<Cmd>();
        let (init_tx, init_rx) = mpsc::channel::<Result<()>>();

        let worker = std::thread::Builder::new()
            .name("shenava-audio".to_string())
            .spawn(move || audio_worker(device_filter, rx, init_tx))
            .map_err(|e| DictateError::Audio(format!("failed to spawn audio thread: {e}")))?;

        init_rx
            .recv()
            .map_err(|_| DictateError::Audio("audio worker exited during init".to_string()))??;

        Ok(Self {
            tx,
            worker: Some(worker),
        })
    }
}

impl Drop for CpalAudioCapture {
    fn drop(&mut self) {
        let _ = self.tx.send(Cmd::Shutdown);
        if let Some(handle) = self.worker.take() {
            let _ = handle.join();
        }
    }
}

impl AudioCapture for CpalAudioCapture {
    fn start(&mut self) -> Result<()> {
        let (reply_tx, reply_rx) = mpsc::channel();
        self.tx
            .send(Cmd::Start(reply_tx))
            .map_err(|_| DictateError::Audio("audio worker stopped".to_string()))?;
        reply_rx
            .recv()
            .map_err(|_| DictateError::Audio("audio worker dropped reply".to_string()))?
    }

    fn drain_chunk(&mut self) -> Result<Vec<f32>> {
        let (reply_tx, reply_rx) = mpsc::channel();
        self.tx
            .send(Cmd::Drain(reply_tx))
            .map_err(|_| DictateError::Audio("audio worker stopped".to_string()))?;
        reply_rx
            .recv()
            .map_err(|_| DictateError::Audio("audio worker dropped reply".to_string()))?
    }

    fn stop(&mut self) -> Result<Vec<f32>> {
        let (reply_tx, reply_rx) = mpsc::channel();
        self.tx
            .send(Cmd::Stop(reply_tx))
            .map_err(|_| DictateError::Audio("audio worker stopped".to_string()))?;
        reply_rx
            .recv()
            .map_err(|_| DictateError::Audio("audio worker dropped reply".to_string()))?
    }

    fn device_info(&self) -> Result<AudioDeviceInfo> {
        let (reply_tx, reply_rx) = mpsc::channel();
        self.tx
            .send(Cmd::DeviceInfo(reply_tx))
            .map_err(|_| DictateError::Audio("audio worker stopped".to_string()))?;
        reply_rx
            .recv()
            .map_err(|_| DictateError::Audio("audio worker dropped reply".to_string()))?
    }
}

struct ActiveStream {
    _stream: Stream,
    buffer: Arc<Mutex<Vec<f32>>>,
    channels: usize,
    resampler: StreamingResampler,
    conditioner: AudioConditioner,
}

/// Enumerate available audio input devices, deduplicated by name while preserving order.
pub fn list_input_devices() -> Result<Vec<AudioDeviceInfo>> {
    let host = cpal::default_host();
    let devices = host
        .input_devices()
        .map_err(|e| DictateError::Audio(format!("failed to enumerate input devices: {e}")))?;

    let mut out = Vec::new();
    let mut seen = std::collections::HashSet::new();
    for dev in devices {
        let Ok(desc) = dev.description() else {
            continue;
        };
        let name = desc.name().to_string();
        if !seen.insert(name.clone()) {
            continue;
        }
        let (sample_rate, channels) = match dev.default_input_config() {
            Ok(cfg) => (cfg.sample_rate(), cfg.channels()),
            Err(_) => (0, 0),
        };
        out.push(AudioDeviceInfo {
            name,
            sample_rate,
            channels,
        });
    }
    Ok(out)
}

fn select_device(filter: &str) -> Result<Device> {
    let host = cpal::default_host();
    if filter.trim().is_empty() {
        return host
            .default_input_device()
            .ok_or_else(|| DictateError::Audio("no default input device found".to_string()));
    }
    let needle = filter.to_ascii_lowercase();
    let devices = host
        .input_devices()
        .map_err(|e| DictateError::Audio(format!("failed to enumerate input devices: {e}")))?;
    for dev in devices {
        if let Ok(desc) = dev.description()
            && desc.name().to_ascii_lowercase().contains(&needle)
        {
            return Ok(dev);
        }
    }
    Err(DictateError::Audio(format!(
        "no input device matching '{filter}'"
    )))
}

fn audio_worker(device_filter: String, rx: mpsc::Receiver<Cmd>, init_tx: Sender<Result<()>>) {
    if let Err(e) = select_device(&device_filter).and_then(|d| {
        d.default_input_config()
            .map_err(|err| DictateError::Audio(format!("no default input config: {err}")))
    }) {
        let _ = init_tx.send(Err(e));
        return;
    }
    let _ = init_tx.send(Ok(()));

    let mut active: Option<ActiveStream> = None;

    while let Ok(cmd) = rx.recv() {
        match cmd {
            Cmd::Start(reply) => {
                if active.is_some() {
                    let _ = reply.send(Ok(()));
                    continue;
                }
                match open_stream(&device_filter) {
                    Ok(stream) => {
                        active = Some(stream);
                        let _ = reply.send(Ok(()));
                    }
                    Err(e) => {
                        let _ = reply.send(Err(e));
                    }
                }
            }
            Cmd::Drain(reply) => {
                if let Some(stream) = active.as_mut() {
                    let raw = match stream.buffer.lock() {
                        Ok(mut g) => std::mem::take(&mut *g),
                        Err(p) => std::mem::take(&mut *p.into_inner()),
                    };
                    if raw.is_empty() {
                        let _ = reply.send(Ok(Vec::new()));
                    } else {
                        let mono = downmix_to_mono(&raw, stream.channels);
                        let mut resampled = stream.resampler.process(&mono);
                        stream.conditioner.process(&mut resampled);
                        let _ = reply.send(Ok(resampled));
                    }
                } else {
                    let _ = reply.send(Ok(Vec::new()));
                }
            }
            Cmd::Stop(reply) => {
                if let Some(mut stream) = active.take() {
                    let ch = stream.channels;
                    let buf = stream.buffer;
                    drop(stream._stream); // close mic stream immediately
                    let raw = match buf.lock() {
                        Ok(mut g) => std::mem::take(&mut *g),
                        Err(p) => std::mem::take(&mut *p.into_inner()),
                    };
                    let mut resampled = if raw.is_empty() {
                        Vec::new()
                    } else {
                        let mono = downmix_to_mono(&raw, ch);
                        stream.resampler.process(&mono)
                    };
                    resampled.extend(stream.resampler.finish());
                    stream.conditioner.process(&mut resampled);
                    let _ = reply.send(Ok(resampled));
                } else {
                    let _ = reply.send(Ok(Vec::new()));
                }
            }
            Cmd::DeviceInfo(reply) => {
                let res = select_device(&device_filter).and_then(|dev| {
                    let name = dev
                        .description()
                        .map(|d| d.name().to_string())
                        .unwrap_or_else(|_| "unknown".to_string());
                    let cfg = dev.default_input_config().map_err(|e| {
                        DictateError::Audio(format!("failed to query input config: {e}"))
                    })?;
                    Ok(AudioDeviceInfo {
                        name,
                        sample_rate: cfg.sample_rate(),
                        channels: cfg.channels(),
                    })
                });
                let _ = reply.send(res);
            }
            Cmd::Shutdown => {
                drop(active.take());
                break;
            }
        }
    }
}

fn open_stream(device_filter: &str) -> Result<ActiveStream> {
    let device = select_device(device_filter)?;
    let default_cfg = device
        .default_input_config()
        .map_err(|e| DictateError::Audio(format!("failed to get default input config: {e}")))?;

    let sample_format = default_cfg.sample_format();
    let mut stream_cfg: StreamConfig = default_cfg.clone().into();

    // Prefer 16 kHz mono if supported in device's supported ranges to avoid resampling
    if let Ok(ranges) = device.supported_input_configs() {
        for range in ranges {
            if range.channels() == 1
                && range.sample_format() == sample_format
                && range.min_sample_rate() <= TARGET_SAMPLE_RATE
                && range.max_sample_rate() >= TARGET_SAMPLE_RATE
            {
                stream_cfg = range.with_sample_rate(TARGET_SAMPLE_RATE).into();
                break;
            }
        }
    }

    let sample_rate = stream_cfg.sample_rate;
    let channels = stream_cfg.channels as usize;
    let buffer = Arc::new(Mutex::new(Vec::<f32>::with_capacity(
        sample_rate as usize * channels * 4,
    )));
    let buf_clone = Arc::clone(&buffer);

    let err_fn = |err: cpal::Error| {
        tracing::error!("cpal input stream error: {err}");
    };

    let stream = match sample_format {
        SampleFormat::F32 => device.build_input_stream(
            stream_cfg,
            move |data: &[f32], _| {
                if let Ok(mut g) = buf_clone.lock() {
                    g.extend_from_slice(data);
                }
            },
            err_fn,
            None,
        ),
        SampleFormat::I16 => device.build_input_stream(
            stream_cfg,
            move |data: &[i16], _| {
                if let Ok(mut g) = buf_clone.lock() {
                    g.extend(data.iter().map(|&s| s as f32 / i16::MAX as f32));
                }
            },
            err_fn,
            None,
        ),
        SampleFormat::U16 => device.build_input_stream(
            stream_cfg,
            move |data: &[u16], _| {
                if let Ok(mut g) = buf_clone.lock() {
                    g.extend(
                        data.iter()
                            .map(|&s| (s as f32 - 32768.0) / 32768.0),
                    );
                }
            },
            err_fn,
            None,
        ),
        other => {
            return Err(DictateError::Audio(format!(
                "unsupported sample format: {other:?}"
            )));
        }
    }
    .map_err(|e| DictateError::Audio(format!("failed to build input stream: {e}")))?;

    stream
        .play()
        .map_err(|e| DictateError::Audio(format!("failed to start input stream: {e}")))?;

    Ok(ActiveStream {
        _stream: stream,
        buffer,
        channels,
        resampler: StreamingResampler::new(sample_rate, TARGET_SAMPLE_RATE),
        conditioner: AudioConditioner::new(),
    })
}
