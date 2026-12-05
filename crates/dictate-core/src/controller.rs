use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{Receiver, RecvTimeoutError};
use std::time::{Duration, Instant};

use crate::config::Config;
use crate::error::Result;
use crate::traits::{AsrEngine, AudioCapture, HotkeyEvent, Notifier, TextInjector};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum State {
    Idle,
    Recording { started_at: Instant },
}

pub struct DictationController {
    config: Config,
    asr: Arc<dyn AsrEngine>,
    audio: Box<dyn AudioCapture>,
    injector: Box<dyn TextInjector>,
    notifier: Arc<dyn Notifier>,
}

impl DictationController {
    pub fn new(
        config: Config,
        asr: Arc<dyn AsrEngine>,
        audio: Box<dyn AudioCapture>,
        injector: Box<dyn TextInjector>,
        notifier: Arc<dyn Notifier>,
    ) -> Self {
        Self {
            config,
            asr,
            audio,
            injector,
            notifier,
        }
    }

    pub fn run(&mut self, rx: Receiver<HotkeyEvent>, shutdown: Arc<AtomicBool>) -> Result<()> {
        let mut state = State::Idle;
        let min_hold = Duration::from_millis(self.config.hotkey.min_hold_ms);
        let max_duration = Duration::from_secs(self.config.hotkey.max_duration_secs.max(1));
        let idle_unload = Duration::from_secs(self.config.asr.idle_unload_secs);

        while !shutdown.load(Ordering::Relaxed) {
            let timeout = match state {
                State::Idle => Duration::from_secs(5),
                State::Recording { started_at } => {
                    let elapsed = started_at.elapsed();
                    if elapsed >= max_duration {
                        tracing::warn!("max recording duration reached; stopping capture");
                        self.finish_recording(started_at, min_hold);
                        state = State::Idle;
                        continue;
                    }
                    (max_duration - elapsed).min(Duration::from_millis(250))
                }
            };

            match rx.recv_timeout(timeout) {
                Ok(HotkeyEvent::Pressed) => {
                    if matches!(state, State::Idle) {
                        if let Err(e) = self.audio.start() {
                            tracing::error!("failed to start audio capture: {e}");
                            self.notifier.notify("Dictation error", &format!("Microphone error: {e}"));
                            continue;
                        }
                        if !self.asr.is_loaded() {
                            let asr = Arc::clone(&self.asr);
                            std::thread::spawn(move || {
                                if let Err(e) = asr.preload() {
                                    tracing::error!("background model preload failed: {e}");
                                }
                            });
                        }
                        if self.config.notifications.show_recording_status {
                            self.notifier.notify("Listening…", "Hold key while speaking");
                        }
                        tracing::debug!("recording started");
                        state = State::Recording {
                            started_at: Instant::now(),
                        };
                    }
                }
                Ok(HotkeyEvent::Released) => {
                    if let State::Recording { started_at } = state {
                        self.finish_recording(started_at, min_hold);
                        state = State::Idle;
                    }
                }
                Err(RecvTimeoutError::Timeout) => {
                    if matches!(state, State::Idle) && self.config.asr.idle_unload_secs > 0 {
                        self.asr.unload_if_idle(idle_unload);
                    }
                }
                Err(RecvTimeoutError::Disconnected) => {
                    if let State::Recording { .. } = state {
                        let _ = self.audio.stop();
                    }
                    break;
                }
            }
        }

        if let State::Recording { .. } = state {
            let _ = self.audio.stop();
        }
        Ok(())
    }

    fn finish_recording(&mut self, started_at: Instant, min_hold: Duration) {
        let held = started_at.elapsed();
        let samples = match self.audio.stop() {
            Ok(s) => s,
            Err(e) => {
                tracing::error!("failed to stop audio capture: {e}");
                return;
            }
        };

        if held < min_hold {
            tracing::debug!(held_ms = held.as_millis() as u64, "ignoring short tap");
            return;
        }
        if samples.is_empty() {
            tracing::debug!("captured 0 audio samples");
            return;
        }

        match self
            .asr
            .transcribe(&samples, &self.config.asr.languages, self.config.asr.beam)
        {
            Ok(transcript) => {
                let mut text = transcript.text;
                if text.is_empty() {
                    tracing::debug!(
                        audio_ms = transcript.audio_duration.as_millis() as u64,
                        decode_ms = transcript.decode_duration.as_millis() as u64,
                        "empty transcript (silence or no speech)"
                    );
                    return;
                }
                if self.config.asr.append_space {
                    text.push(' ');
                }
                let rtf = if transcript.audio_duration.as_secs_f64() > 0.0 {
                    transcript.decode_duration.as_secs_f64()
                        / transcript.audio_duration.as_secs_f64()
                } else {
                    0.0
                };
                tracing::info!(
                    chars = text.chars().count(),
                    lang = transcript.language.as_deref().unwrap_or("?"),
                    audio_ms = transcript.audio_duration.as_millis() as u64,
                    decode_ms = transcript.decode_duration.as_millis() as u64,
                    rtf = format_args!("{rtf:.3}"),
                    "transcribed utterance"
                );

                if let Err(e) = self.injector.inject_text(&text) {
                    tracing::error!("text injection failed: {e}");
                    self.notifier
                        .notify("Dictation injection failed", &format!("{e}"));
                }
            }
            Err(e) => {
                tracing::error!("transcription failed: {e}");
                self.notifier.notify("Dictation error", &format!("{e}"));
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::traits::{AudioDeviceInfo, NullNotifier, Transcript};
    use std::sync::Mutex;
    use std::sync::mpsc;

    struct MockAsr {
        loaded: AtomicBool,
        response: String,
    }

    impl AsrEngine for MockAsr {
        fn preload(&self) -> Result<()> {
            self.loaded.store(true, Ordering::SeqCst);
            Ok(())
        }
        fn unload_if_idle(&self, _idle_for: Duration) -> bool {
            false
        }
        fn is_loaded(&self) -> bool {
            self.loaded.load(Ordering::SeqCst)
        }
        fn transcribe(
            &self,
            audio_16k: &[f32],
            _languages: &[String],
            _beam: usize,
        ) -> Result<Transcript> {
            Ok(Transcript {
                text: self.response.clone(),
                language: Some("fa".into()),
                audio_duration: Duration::from_secs_f64(audio_16k.len() as f64 / 16000.0),
                decode_duration: Duration::from_millis(12),
            })
        }
        fn supported_languages(&self) -> Result<Vec<String>> {
            Ok(vec!["fa".into(), "en".into()])
        }
    }

    struct MockAudio {
        active: bool,
        samples: Vec<f32>,
    }

    impl AudioCapture for MockAudio {
        fn start(&mut self) -> Result<()> {
            self.active = true;
            Ok(())
        }
        fn stop(&mut self) -> Result<Vec<f32>> {
            self.active = false;
            Ok(self.samples.clone())
        }
        fn device_info(&self) -> Result<AudioDeviceInfo> {
            Ok(AudioDeviceInfo {
                name: "mock".into(),
                sample_rate: 16000,
                channels: 1,
            })
        }
    }

    struct MockInjector {
        injected: Arc<Mutex<Vec<String>>>,
    }

    impl TextInjector for MockInjector {
        fn backend_name(&self) -> &'static str {
            "mock"
        }
        fn inject_text(&mut self, text: &str) -> Result<()> {
            self.injected.lock().unwrap().push(text.to_string());
            Ok(())
        }
    }

    #[test]
    fn press_and_hold_transcribes_and_injects() {
        let mut cfg = Config::default();
        cfg.hotkey.min_hold_ms = 20;
        cfg.asr.append_space = true;

        let asr = Arc::new(MockAsr {
            loaded: AtomicBool::new(false),
            response: "سلام".into(),
        });
        let audio = Box::new(MockAudio {
            active: false,
            samples: vec![0.1; 16000],
        });
        let injected = Arc::new(Mutex::new(Vec::new()));
        let injector = Box::new(MockInjector {
            injected: Arc::clone(&injected),
        });
        let notifier = Arc::new(NullNotifier);

        let mut ctrl = DictationController::new(cfg, asr.clone(), audio, injector, notifier);
        let (tx, rx) = mpsc::channel();
        let shutdown = Arc::new(AtomicBool::new(false));
        let shutdown_thread = Arc::clone(&shutdown);

        let handle = std::thread::spawn(move || ctrl.run(rx, shutdown_thread));
        tx.send(HotkeyEvent::Pressed).unwrap();
        std::thread::sleep(Duration::from_millis(50));
        tx.send(HotkeyEvent::Released).unwrap();
        std::thread::sleep(Duration::from_millis(50));
        shutdown.store(true, Ordering::SeqCst);
        drop(tx);
        handle.join().unwrap().unwrap();

        assert_eq!(*injected.lock().unwrap(), vec!["سلام ".to_string()]);
        assert!(asr.is_loaded());
    }

    #[test]
    fn short_tap_is_ignored() {
        let mut cfg = Config::default();
        cfg.hotkey.min_hold_ms = 200;

        let asr = Arc::new(MockAsr {
            loaded: AtomicBool::new(true),
            response: "ignored".into(),
        });
        let audio = Box::new(MockAudio {
            active: false,
            samples: vec![0.1; 1600],
        });
        let injected = Arc::new(Mutex::new(Vec::new()));
        let injector = Box::new(MockInjector {
            injected: Arc::clone(&injected),
        });

        let mut ctrl =
            DictationController::new(cfg, asr, audio, injector, Arc::new(NullNotifier));
        let (tx, rx) = mpsc::channel();
        let shutdown = Arc::new(AtomicBool::new(false));

        let handle = std::thread::spawn({
            let shutdown = Arc::clone(&shutdown);
            move || ctrl.run(rx, shutdown)
        });
        tx.send(HotkeyEvent::Pressed).unwrap();
        tx.send(HotkeyEvent::Released).unwrap();
        std::thread::sleep(Duration::from_millis(30));
        shutdown.store(true, Ordering::SeqCst);
        drop(tx);
        handle.join().unwrap().unwrap();

        assert!(injected.lock().unwrap().is_empty());
    }
}
