use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{Receiver, RecvTimeoutError};
use std::time::{Duration, Instant};

use crate::config::{AsrMode, Config};
use crate::error::Result;
use crate::traits::{
    AsrEngine, AsrSession, AudioCapture, HotkeyEvent, Notifier, StreamUpdate, TextInjector,
};

struct StreamingState {
    session: Box<dyn AsrSession>,
    displayed_open: String,
    has_committed: bool,
    pending_commits: Vec<String>,
    total_chars: usize,
    total_samples: usize,
    can_emit_live: bool,
}

enum State {
    Idle,
    Recording {
        started_at: Instant,
        streaming: Option<StreamingState>,
        last_poll: Instant,
    },
}

/// Computes `(chars_to_backspace, suffix_to_insert)` to transform `displayed` into `target`
/// using the longest common `char` prefix (safe for multi-byte UTF-8, Persian, and ZWNJ).
pub fn compute_text_diff<'a>(displayed: &str, target: &'a str) -> (usize, &'a str) {
    let mut prefix_bytes = 0usize;
    for (a, b) in displayed.chars().zip(target.chars()) {
        if a != b {
            break;
        }
        prefix_bytes += a.len_utf8();
    }
    let delete_chars = displayed[prefix_bytes..].chars().count();
    let suffix = &target[prefix_bytes..];
    (delete_chars, suffix)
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
        let max_duration = (self.config.hotkey.max_duration_secs > 0)
            .then(|| Duration::from_secs(self.config.hotkey.max_duration_secs));
        let idle_unload = Duration::from_secs(self.config.asr.idle_unload_secs);
        let stream_interval =
            Duration::from_millis(self.config.asr.stream_interval_ms.clamp(40, 1000));
        let trigger_is_bare_modifier = self
            .config
            .parsed_hotkey()
            .map(|t| t.is_bare_modifier())
            .unwrap_or(false);

        while !shutdown.load(Ordering::Relaxed) {
            let timeout = match &state {
                State::Idle => Duration::from_secs(5),
                State::Recording {
                    started_at,
                    streaming,
                    last_poll,
                } => {
                    let elapsed = started_at.elapsed();
                    if let Some(max_dur) = max_duration
                        && elapsed >= max_dur
                    {
                        tracing::warn!("max recording duration reached; stopping capture");
                        let old = std::mem::replace(&mut state, State::Idle);
                        self.finish_state(old, min_hold);
                        continue;
                    }
                    let remaining = max_duration.map(|d| d - elapsed);
                    let poll_wait = if self.config.asr.mode == AsrMode::Streaming {
                        if streaming.is_none() {
                            if elapsed >= min_hold {
                                Duration::from_millis(5)
                            } else {
                                min_hold - elapsed
                            }
                        } else {
                            let since_poll = last_poll.elapsed();
                            if since_poll >= stream_interval {
                                Duration::from_millis(5)
                            } else {
                                stream_interval - since_poll
                            }
                        }
                    } else {
                        Duration::from_millis(250)
                    };
                    match remaining {
                        Some(rem) => rem.min(poll_wait),
                        None => poll_wait,
                    }
                }
            };

            match rx.recv_timeout(timeout) {
                Ok(HotkeyEvent::Pressed) => {
                    if matches!(state, State::Idle) {
                        if let Err(e) = self.audio.start() {
                            tracing::error!("failed to start audio capture: {e}");
                            self.notifier
                                .notify("Dictation error", &format!("Microphone error: {e}"));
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
                            streaming: None,
                            last_poll: Instant::now(),
                        };
                    }
                }
                Ok(HotkeyEvent::Released) => {
                    if !matches!(state, State::Idle) {
                        let old = std::mem::replace(&mut state, State::Idle);
                        self.finish_state(old, min_hold);
                    }
                }
                Err(RecvTimeoutError::Timeout) => match &mut state {
                    State::Idle => {
                        if self.config.asr.idle_unload_secs > 0 {
                            self.asr.unload_if_idle(idle_unload);
                        }
                    }
                    State::Recording {
                        started_at,
                        streaming,
                        last_poll,
                    } => {
                        if self.config.asr.mode == AsrMode::Streaming {
                            if streaming.is_none() && started_at.elapsed() >= min_hold {
                                if let Err(e) = self.injector.begin_session() {
                                    tracing::warn!("injector begin_session failed: {e}");
                                }
                                let can_emit_live = self.injector.supports_live_while_held()
                                    || !trigger_is_bare_modifier;
                                match self.asr.start_session(
                                    &self.config.asr.languages,
                                    self.config.asr.beam,
                                ) {
                                    Ok(session) => {
                                        *streaming = Some(StreamingState {
                                            session,
                                            displayed_open: String::new(),
                                            has_committed: false,
                                            pending_commits: Vec::new(),
                                            total_chars: 0,
                                            total_samples: 0,
                                            can_emit_live,
                                        });
                                        *last_poll = Instant::now();
                                    }
                                    Err(e) => {
                                        tracing::error!("failed to start ASR session: {e}");
                                    }
                                }
                            }

                            if let Some(st) = streaming.as_mut()
                                && last_poll.elapsed() >= stream_interval
                            {
                                *last_poll = Instant::now();
                                match self.audio.drain_chunk() {
                                    Ok(chunk) if !chunk.is_empty() => {
                                        st.total_samples += chunk.len();
                                        match st.session.push(&chunk) {
                                            Ok(updates) => {
                                                apply_stream_updates(
                                                    &mut *self.injector,
                                                    st,
                                                    updates,
                                                );
                                            }
                                            Err(e) => {
                                                tracing::error!("ASR session push failed: {e}");
                                            }
                                        }
                                    }
                                    Ok(_) => {}
                                    Err(e) => {
                                        tracing::warn!("audio drain_chunk failed: {e}");
                                    }
                                }
                            }
                        }
                    }
                },
                Err(RecvTimeoutError::Disconnected) => {
                    if !matches!(state, State::Idle) {
                        let _ = self.audio.stop();
                        let _ = self.injector.end_session();
                    }
                    break;
                }
            }
        }

        if !matches!(state, State::Idle) {
            let _ = self.audio.stop();
            let _ = self.injector.end_session();
        }
        Ok(())
    }

    fn finish_state(&mut self, state: State, min_hold: Duration) {
        let State::Recording {
            started_at,
            streaming,
            ..
        } = state
        else {
            return;
        };

        let held = started_at.elapsed();
        let samples = match self.audio.stop() {
            Ok(s) => s,
            Err(e) => {
                tracing::error!("failed to stop audio capture: {e}");
                if streaming.is_some() {
                    let _ = self.injector.end_session();
                }
                return;
            }
        };

        if held < min_hold {
            tracing::debug!(held_ms = held.as_millis() as u64, "ignoring short tap");
            if streaming.is_some() {
                let _ = self.injector.end_session();
            }
            return;
        }

        if let Some(mut st) = streaming {
            let t0 = Instant::now();
            if !samples.is_empty() {
                st.total_samples += samples.len();
                match st.session.push(&samples) {
                    Ok(updates) => apply_stream_updates(&mut *self.injector, &mut st, updates),
                    Err(e) => tracing::error!("final ASR push failed: {e}"),
                }
            }
            match st.session.finish() {
                Ok(updates) => apply_stream_updates(&mut *self.injector, &mut st, updates),
                Err(e) => tracing::error!("ASR finish failed: {e}"),
            }

            if !st.can_emit_live {
                let joined = st.pending_commits.join(" ");
                if !joined.is_empty() {
                    st.total_chars = joined.chars().count();
                    let out = if self.config.asr.append_space {
                        format!("{joined} ")
                    } else {
                        joined
                    };
                    if let Err(e) = self.injector.inject_text(&out) {
                        tracing::error!("text injection failed: {e}");
                        self.notifier
                            .notify("Dictation injection failed", &format!("{e}"));
                    }
                }
            } else {
                // Clear any leftover uncommitted preedit if nothing replaced it
                if !st.displayed_open.is_empty() {
                    let _ = self.injector.delete_chars(st.displayed_open.chars().count());
                    st.displayed_open.clear();
                } else {
                    let _ = self.injector.update_preedit("");
                }
                if self.config.asr.append_space && st.has_committed {
                    let _ = self.injector.inject_text(" ");
                }
            }

            if let Err(e) = self.injector.end_session() {
                tracing::warn!("injector end_session failed: {e}");
            }

            let audio_ms = (st.total_samples as f64 / 16.0) as u64;
            tracing::info!(
                chars = st.total_chars,
                lang = st.session.language(),
                audio_ms,
                finish_ms = t0.elapsed().as_millis() as u64,
                "finished streaming utterance"
            );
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

                let _ = self.injector.begin_session();
                if let Err(e) = self.injector.inject_text(&text) {
                    tracing::error!("text injection failed: {e}");
                    self.notifier
                        .notify("Dictation injection failed", &format!("{e}"));
                }
                let _ = self.injector.end_session();
            }
            Err(e) => {
                tracing::error!("transcription failed: {e}");
                self.notifier.notify("Dictation error", &format!("{e}"));
            }
        }
    }
}

fn apply_stream_updates(
    injector: &mut dyn TextInjector,
    st: &mut StreamingState,
    updates: Vec<StreamUpdate>,
) {
    for upd in updates {
        match upd {
            StreamUpdate::Partial(raw) => {
                if !st.can_emit_live {
                    continue;
                }
                let display = if st.has_committed && !raw.is_empty() {
                    format!(" {raw}")
                } else {
                    raw
                };
                match injector.update_preedit(&display) {
                    Ok(true) => {
                        st.displayed_open.clear();
                    }
                    Ok(false) => {
                        let (del, suffix) = compute_text_diff(&st.displayed_open, &display);
                        if del > 0 {
                            let _ = injector.delete_chars(del);
                        }
                        if !suffix.is_empty() {
                            let _ = injector.inject_text(suffix);
                        }
                        st.displayed_open = display;
                    }
                    Err(e) => {
                        tracing::warn!("update_preedit failed: {e}");
                    }
                }
            }
            StreamUpdate::Commit(raw) => {
                if raw.is_empty() {
                    continue;
                }
                if !st.can_emit_live {
                    st.pending_commits.push(raw);
                    continue;
                }
                let commit_text = if st.has_committed {
                    format!(" {raw}")
                } else {
                    raw
                };
                st.total_chars += commit_text.chars().count();
                if st.displayed_open.is_empty() {
                    if let Err(e) = injector.inject_text(&commit_text) {
                        tracing::error!("commit inject_text failed: {e}");
                    }
                } else {
                    let (del, suffix) = compute_text_diff(&st.displayed_open, &commit_text);
                    if del > 0 {
                        let _ = injector.delete_chars(del);
                    }
                    if !suffix.is_empty() {
                        if let Err(e) = injector.inject_text(suffix) {
                            tracing::error!("commit inject_text failed: {e}");
                        }
                    }
                    st.displayed_open.clear();
                }
                st.has_committed = true;
            }
            StreamUpdate::Language(_) => {}
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::traits::{AudioDeviceInfo, NullNotifier, Transcript};
    use std::collections::VecDeque;
    use std::sync::Mutex;
    use std::sync::mpsc;

    #[test]
    fn computes_text_diff_for_persian_and_zwnj() {
        assert_eq!(compute_text_diff("سلام", "سلام دنیا"), (0, " دنیا"));
        assert_eq!(compute_text_diff("سلام حال", "سلام حالت"), (0, "ت"));
        assert_eq!(
            compute_text_diff("می روم", "می\u{200c}روم"),
            (4, "\u{200c}روم")
        );
        assert_eq!(compute_text_diff("سلان", "hello"), (4, "hello"));
        assert_eq!(compute_text_diff("سلام", "سلام"), (0, ""));
    }

    struct MockAsr {
        loaded: AtomicBool,
        response: String,
        stream_script: Mutex<VecDeque<Vec<StreamUpdate>>>,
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
        fn start_session(
            &self,
            _languages: &[String],
            _beam: usize,
        ) -> Result<Box<dyn AsrSession>> {
            let script = self.stream_script.lock().unwrap().clone();
            Ok(Box::new(MockSession { script }))
        }
        fn supported_languages(&self) -> Result<Vec<String>> {
            Ok(vec!["fa".into(), "en".into()])
        }
    }

    struct MockSession {
        script: VecDeque<Vec<StreamUpdate>>,
    }

    impl AsrSession for MockSession {
        fn push(&mut self, _audio_16k: &[f32]) -> Result<Vec<StreamUpdate>> {
            Ok(self.script.pop_front().unwrap_or_default())
        }
        fn finish(&mut self) -> Result<Vec<StreamUpdate>> {
            let mut rest = Vec::new();
            while let Some(v) = self.script.pop_front() {
                rest.extend(v);
            }
            Ok(rest)
        }
        fn language(&self) -> String {
            "fa".to_string()
        }
    }

    struct MockAudio {
        samples: Vec<f32>,
    }

    impl AudioCapture for MockAudio {
        fn start(&mut self) -> Result<()> {
            Ok(())
        }
        fn drain_chunk(&mut self) -> Result<Vec<f32>> {
            Ok(vec![0.1; 1600])
        }
        fn stop(&mut self) -> Result<Vec<f32>> {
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
        native_preedit: bool,
        live_while_held: bool,
        events: Arc<Mutex<Vec<String>>>,
    }

    impl TextInjector for MockInjector {
        fn backend_name(&self) -> &'static str {
            "mock"
        }
        fn begin_session(&mut self) -> Result<()> {
            self.events.lock().unwrap().push("BEGIN".into());
            Ok(())
        }
        fn update_preedit(&mut self, text: &str) -> Result<bool> {
            if self.native_preedit {
                self.events.lock().unwrap().push(format!("PRE:{text}"));
                Ok(true)
            } else {
                Ok(false)
            }
        }
        fn delete_chars(&mut self, count: usize) -> Result<()> {
            self.events.lock().unwrap().push(format!("BS:{count}"));
            Ok(())
        }
        fn supports_live_while_held(&self) -> bool {
            self.live_while_held
        }
        fn inject_text(&mut self, text: &str) -> Result<()> {
            self.events.lock().unwrap().push(format!("TXT:{text}"));
            Ok(())
        }
        fn end_session(&mut self) -> Result<()> {
            self.events.lock().unwrap().push("END".into());
            Ok(())
        }
    }

    #[test]
    fn full_mode_press_and_hold_transcribes_and_injects() {
        let mut cfg = Config::default();
        cfg.asr.mode = AsrMode::Full;
        cfg.hotkey.min_hold_ms = 20;
        cfg.asr.append_space = true;

        let asr = Arc::new(MockAsr {
            loaded: AtomicBool::new(false),
            response: "سلام".into(),
            stream_script: Mutex::new(VecDeque::new()),
        });
        let audio = Box::new(MockAudio {
            samples: vec![0.1; 16000],
        });
        let events = Arc::new(Mutex::new(Vec::new()));
        let injector = Box::new(MockInjector {
            native_preedit: true,
            live_while_held: true,
            events: Arc::clone(&events),
        });

        let mut ctrl =
            DictationController::new(cfg, asr.clone(), audio, injector, Arc::new(NullNotifier));
        let (tx, rx) = mpsc::channel();
        let shutdown = Arc::new(AtomicBool::new(false));
        let handle = std::thread::spawn({
            let shutdown = Arc::clone(&shutdown);
            move || ctrl.run(rx, shutdown)
        });

        tx.send(HotkeyEvent::Pressed).unwrap();
        std::thread::sleep(Duration::from_millis(50));
        tx.send(HotkeyEvent::Released).unwrap();
        std::thread::sleep(Duration::from_millis(50));
        shutdown.store(true, Ordering::SeqCst);
        drop(tx);
        handle.join().unwrap().unwrap();

        assert_eq!(
            *events.lock().unwrap(),
            vec!["BEGIN", "TXT:سلام ", "END"]
        );
        assert!(asr.is_loaded());
    }

    #[test]
    fn streaming_native_preedit_with_autocorrect() {
        let mut cfg = Config::default();
        cfg.asr.mode = AsrMode::Streaming;
        cfg.asr.stream_interval_ms = 40;
        cfg.hotkey.min_hold_ms = 20;
        cfg.hotkey.key = "RightAlt".into();

        let script = VecDeque::from([
            vec![StreamUpdate::Partial("سلام حال".into())],
            vec![StreamUpdate::Partial("سلام حالت شما".into())],
            vec![StreamUpdate::Commit("سلام حالت شما چطوره".into())],
        ]);

        let asr = Arc::new(MockAsr {
            loaded: AtomicBool::new(true),
            response: String::new(),
            stream_script: Mutex::new(script),
        });
        let audio = Box::new(MockAudio {
            samples: vec![0.1; 1600],
        });
        let events = Arc::new(Mutex::new(Vec::new()));
        let injector = Box::new(MockInjector {
            native_preedit: true,
            live_while_held: true,
            events: Arc::clone(&events),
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
        std::thread::sleep(Duration::from_millis(140));
        tx.send(HotkeyEvent::Released).unwrap();
        std::thread::sleep(Duration::from_millis(40));
        shutdown.store(true, Ordering::SeqCst);
        drop(tx);
        handle.join().unwrap().unwrap();

        let ev = events.lock().unwrap().clone();
        assert_eq!(ev.first().map(String::as_str), Some("BEGIN"));
        assert!(ev.contains(&"PRE:سلام حال".to_string()));
        assert!(ev.contains(&"PRE:سلام حالت شما".to_string()));
        assert!(ev.contains(&"TXT:سلام حالت شما چطوره".to_string()));
        assert_eq!(ev.last().map(String::as_str), Some("END"));
    }

    #[test]
    fn streaming_backspace_diff_autocorrect() {
        let mut cfg = Config::default();
        cfg.asr.mode = AsrMode::Streaming;
        cfg.asr.stream_interval_ms = 40;
        cfg.hotkey.min_hold_ms = 20;
        cfg.hotkey.key = "F9".into();

        let script = VecDeque::from([
            vec![StreamUpdate::Partial("سلان".into())],
            vec![StreamUpdate::Commit("سلام".into())],
        ]);

        let asr = Arc::new(MockAsr {
            loaded: AtomicBool::new(true),
            response: String::new(),
            stream_script: Mutex::new(script),
        });
        let audio = Box::new(MockAudio {
            samples: vec![0.1; 1600],
        });
        let events = Arc::new(Mutex::new(Vec::new()));
        let injector = Box::new(MockInjector {
            native_preedit: false,
            live_while_held: true,
            events: Arc::clone(&events),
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
        std::thread::sleep(Duration::from_millis(120));
        tx.send(HotkeyEvent::Released).unwrap();
        std::thread::sleep(Duration::from_millis(40));
        shutdown.store(true, Ordering::SeqCst);
        drop(tx);
        handle.join().unwrap().unwrap();

        let ev = events.lock().unwrap().clone();
        assert_eq!(
            ev,
            vec!["BEGIN", "TXT:سلان", "BS:1", "TXT:م", "END"]
        );
    }

    #[test]
    fn short_tap_is_ignored() {
        let mut cfg = Config::default();
        cfg.hotkey.min_hold_ms = 200;

        let asr = Arc::new(MockAsr {
            loaded: AtomicBool::new(true),
            response: "ignored".into(),
            stream_script: Mutex::new(VecDeque::new()),
        });
        let audio = Box::new(MockAudio {
            samples: vec![0.1; 1600],
        });
        let events = Arc::new(Mutex::new(Vec::new()));
        let injector = Box::new(MockInjector {
            native_preedit: true,
            live_while_held: true,
            events: Arc::clone(&events),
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

        assert!(events.lock().unwrap().is_empty());
    }
}
