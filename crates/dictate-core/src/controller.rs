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
    last_emitted_preedit: String,
    has_native_preedit: bool,
    last_open_partial: String,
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
    Releasing {
        started_at: Instant,
        release_deadline: Instant,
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
        let release_tail = Duration::from_millis(self.config.hotkey.release_tail_ms.min(2000));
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
                State::Releasing {
                    release_deadline, ..
                } => {
                    let now = Instant::now();
                    if now >= *release_deadline {
                        let old = std::mem::replace(&mut state, State::Idle);
                        self.finish_state(old, min_hold);
                        continue;
                    }
                    release_deadline.saturating_duration_since(now)
                }
            };

            match rx.recv_timeout(timeout) {
                Ok(HotkeyEvent::Pressed) => match std::mem::replace(&mut state, State::Idle) {
                    State::Idle => {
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
                            self.notifier
                                .notify("Listening…", "Hold key while speaking");
                        }
                        tracing::debug!("recording started");
                        state = State::Recording {
                            started_at: Instant::now(),
                            streaming: None,
                            last_poll: Instant::now(),
                        };
                    }
                    State::Releasing {
                        started_at,
                        streaming,
                        last_poll,
                        ..
                    } => {
                        // User re-pressed during the release tail window — keep the session alive seamlessly.
                        tracing::debug!(
                            "hotkey re-pressed during release tail; continuing recording"
                        );
                        state = State::Recording {
                            started_at,
                            streaming,
                            last_poll,
                        };
                    }
                    recording @ State::Recording { .. } => {
                        state = recording;
                    }
                },
                Ok(HotkeyEvent::Released) => {
                    if let State::Recording {
                        started_at,
                        mut streaming,
                        last_poll,
                    } = std::mem::replace(&mut state, State::Idle)
                    {
                        let held = started_at.elapsed();
                        if held < min_hold || release_tail.is_zero() {
                            self.finish_recording(started_at, streaming, min_hold);
                        } else {
                            // Clear any active native IME preedit right on key release so browsers
                            // cannot auto-commit stale composition text during the tail/finish window
                            // and then duplicate it when CommitText arrives.
                            if let Some(st) = streaming.as_mut()
                                && st.has_native_preedit
                            {
                                let _ = self.injector.update_preedit("");
                                st.has_native_preedit = false;
                                st.last_emitted_preedit.clear();
                            }
                            state = State::Releasing {
                                started_at,
                                release_deadline: Instant::now() + release_tail,
                                streaming,
                                last_poll,
                            };
                        }
                    }
                }
                Err(RecvTimeoutError::Timeout) => match &mut state {
                    State::Idle => {
                        if self.config.asr.idle_unload_secs > 0 {
                            self.asr.unload_if_idle(idle_unload);
                        }
                    }
                    State::Releasing { .. } => {
                        let old = std::mem::replace(&mut state, State::Idle);
                        self.finish_state(old, min_hold);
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
                                match self
                                    .asr
                                    .start_session(&self.config.asr.languages, self.config.asr.beam)
                                {
                                    Ok(session) => {
                                        *streaming = Some(StreamingState {
                                            session,
                                            displayed_open: String::new(),
                                            last_emitted_preedit: String::new(),
                                            has_native_preedit: false,
                                            last_open_partial: String::new(),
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
                                                    true,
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
                // Teardown of an in-progress recording happens once, after the loop.
                Err(RecvTimeoutError::Disconnected) => break,
            }
        }

        if !matches!(state, State::Idle) {
            let _ = self.audio.stop();
            let _ = self.injector.end_session();
        }
        Ok(())
    }

    fn finish_state(&mut self, state: State, min_hold: Duration) {
        match state {
            State::Recording {
                started_at,
                streaming,
                ..
            }
            | State::Releasing {
                started_at,
                streaming,
                ..
            } => self.finish_recording(started_at, streaming, min_hold),
            State::Idle => {}
        }
    }

    fn finish_recording(
        &mut self,
        started_at: Instant,
        streaming: Option<StreamingState>,
        min_hold: Duration,
    ) {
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
            if st.has_native_preedit {
                let _ = self.injector.update_preedit("");
                st.has_native_preedit = false;
                st.last_emitted_preedit.clear();
            }

            if !samples.is_empty() {
                st.total_samples += samples.len();
                match st.session.push(&samples) {
                    Ok(updates) => {
                        apply_stream_updates(&mut *self.injector, &mut st, updates, false);
                    }
                    Err(e) => tracing::error!("final ASR push failed: {e}"),
                }
            }
            let finish_committed = match st.session.finish() {
                Ok(updates) => apply_stream_updates(&mut *self.injector, &mut st, updates, false),
                Err(e) => {
                    tracing::error!("ASR finish failed: {e}");
                    false
                }
            };

            // Rescue trailing live words if finish() emitted no commit (e.g. tinyasr's <0.2s
            // redecode guard or VAD silence drop on the very end of an utterance).
            if !finish_committed && !st.last_open_partial.is_empty() {
                let rescued = std::mem::take(&mut st.last_open_partial);
                tracing::debug!(
                    chars = rescued.chars().count(),
                    "rescuing uncommitted trailing partial"
                );
                apply_stream_updates(
                    &mut *self.injector,
                    &mut st,
                    vec![StreamUpdate::Commit(rescued)],
                    false,
                );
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
                // Clear any leftover uncommitted text if nothing replaced it
                if !st.displayed_open.is_empty() {
                    let _ = self
                        .injector
                        .delete_chars(st.displayed_open.chars().count());
                    st.displayed_open.clear();
                } else if st.has_native_preedit {
                    let _ = self.injector.update_preedit("");
                    st.has_native_preedit = false;
                    st.last_emitted_preedit.clear();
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

fn emit_live_commit(injector: &mut dyn TextInjector, st: &mut StreamingState, raw: String) {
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
        if !suffix.is_empty()
            && let Err(e) = injector.inject_text(suffix)
        {
            tracing::error!("commit inject_text failed: {e}");
        }
        st.displayed_open.clear();
    }
    st.has_native_preedit = false;
    st.last_emitted_preedit.clear();
    st.has_committed = true;
}

/// Applies a batch of ASR updates, coalescing intermediate `Partial` updates within the batch
/// so rapid multi-frame updates never flood IBus/browsers with redundant preedit signals.
/// Returns `true` if at least one `Commit` or `Replace` was processed.
fn apply_stream_updates(
    injector: &mut dyn TextInjector,
    st: &mut StreamingState,
    updates: Vec<StreamUpdate>,
    emit_partials: bool,
) -> bool {
    let mut any_committed = false;

    for idx in 0..updates.len() {
        match &updates[idx] {
            StreamUpdate::Partial(raw) => {
                if emit_partials || !raw.is_empty() {
                    st.last_open_partial = raw.clone();
                }
                if !emit_partials || !st.can_emit_live {
                    continue;
                }
                // Skip superseded partials within the same batch (followed by another Partial/Commit/Replace)
                let superseded = updates[idx + 1..].iter().any(|next| {
                    matches!(
                        next,
                        StreamUpdate::Partial(_)
                            | StreamUpdate::Commit(_)
                            | StreamUpdate::Replace(_)
                    )
                });
                if superseded {
                    continue;
                }

                let display = if st.has_committed && !raw.is_empty() {
                    format!(" {raw}")
                } else {
                    raw.clone()
                };
                if display == st.last_emitted_preedit
                    && (!display.is_empty()
                        || (!st.has_native_preedit && st.displayed_open.is_empty()))
                {
                    continue;
                }
                match injector.update_preedit(&display) {
                    Ok(true) => {
                        st.displayed_open.clear();
                        st.has_native_preedit = !display.is_empty();
                        st.last_emitted_preedit = display;
                    }
                    Ok(false) => {
                        let (del, suffix) = compute_text_diff(&st.displayed_open, &display);
                        if del > 0 {
                            let _ = injector.delete_chars(del);
                        }
                        if !suffix.is_empty() {
                            let _ = injector.inject_text(suffix);
                        }
                        st.displayed_open = display.clone();
                        st.has_native_preedit = false;
                        st.last_emitted_preedit = display;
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
                st.last_open_partial.clear();
                any_committed = true;
                if !st.can_emit_live {
                    st.pending_commits.push(raw.clone());
                    continue;
                }
                emit_live_commit(injector, st, raw.clone());
            }
            StreamUpdate::Replace(raw) => {
                if raw.is_empty() {
                    continue;
                }
                st.last_open_partial.clear();
                any_committed = true;
                if !st.can_emit_live {
                    st.pending_commits.clear();
                    st.pending_commits.push(raw.clone());
                } else if !st.has_committed {
                    emit_live_commit(injector, st, raw.clone());
                } else {
                    tracing::debug!(
                        "ignoring StreamUpdate::Replace after live commits to avoid text duplication"
                    );
                }
            }
            StreamUpdate::Language(_) => {}
        }
    }

    any_committed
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

    /// Waits for a polled event; fixed sleeps are too short on loaded CI runners.
    fn wait_for_event(events: &Mutex<Vec<String>>, wanted: &str) {
        let deadline = std::time::Instant::now() + Duration::from_secs(10);
        while !events.lock().unwrap().iter().any(|e| e == wanted) {
            assert!(std::time::Instant::now() < deadline, "never saw {wanted}");
            std::thread::sleep(Duration::from_millis(5));
        }
    }

    #[test]
    fn full_mode_press_and_hold_transcribes_and_injects() {
        let mut cfg = Config::default();
        cfg.asr.mode = AsrMode::Full;
        cfg.hotkey.min_hold_ms = 20;
        cfg.hotkey.release_tail_ms = 0;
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

        assert_eq!(*events.lock().unwrap(), vec!["BEGIN", "TXT:سلام ", "END"]);
        assert!(asr.is_loaded());
    }

    #[test]
    fn streaming_native_preedit_with_autocorrect() {
        let mut cfg = Config::default();
        cfg.asr.mode = AsrMode::Streaming;
        cfg.asr.stream_interval_ms = 40;
        cfg.hotkey.min_hold_ms = 20;
        cfg.hotkey.release_tail_ms = 0;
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

        let mut ctrl = DictationController::new(cfg, asr, audio, injector, Arc::new(NullNotifier));
        let (tx, rx) = mpsc::channel();
        let shutdown = Arc::new(AtomicBool::new(false));
        let handle = std::thread::spawn({
            let shutdown = Arc::clone(&shutdown);
            move || ctrl.run(rx, shutdown)
        });

        tx.send(HotkeyEvent::Pressed).unwrap();
        wait_for_event(&events, "PRE:سلام حالت شما");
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
        cfg.hotkey.release_tail_ms = 0;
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

        let mut ctrl = DictationController::new(cfg, asr, audio, injector, Arc::new(NullNotifier));
        let (tx, rx) = mpsc::channel();
        let shutdown = Arc::new(AtomicBool::new(false));
        let handle = std::thread::spawn({
            let shutdown = Arc::clone(&shutdown);
            move || ctrl.run(rx, shutdown)
        });

        tx.send(HotkeyEvent::Pressed).unwrap();
        wait_for_event(&events, "TXT:م");
        tx.send(HotkeyEvent::Released).unwrap();
        std::thread::sleep(Duration::from_millis(40));
        shutdown.store(true, Ordering::SeqCst);
        drop(tx);
        handle.join().unwrap().unwrap();

        let ev = events.lock().unwrap().clone();
        assert_eq!(ev, vec!["BEGIN", "TXT:سلان", "BS:1", "TXT:م", "END"]);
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

        let mut ctrl = DictationController::new(cfg, asr, audio, injector, Arc::new(NullNotifier));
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

    #[test]
    fn release_tail_clears_preedit_immediately_and_commits_after_tail() {
        let mut cfg = Config::default();
        cfg.asr.mode = AsrMode::Streaming;
        cfg.asr.stream_interval_ms = 40;
        cfg.hotkey.min_hold_ms = 20;
        cfg.hotkey.release_tail_ms = 120;
        cfg.hotkey.key = "RightAlt".into();

        let script = VecDeque::from([
            vec![StreamUpdate::Partial("سلام دنیا".into())],
            vec![
                StreamUpdate::Partial("سلام دنیای جدید".into()),
                StreamUpdate::Commit("سلام دنیای جدید".into()),
                StreamUpdate::Partial(String::new()),
            ],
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

        let mut ctrl = DictationController::new(cfg, asr, audio, injector, Arc::new(NullNotifier));
        let (tx, rx) = mpsc::channel();
        let shutdown = Arc::new(AtomicBool::new(false));
        let handle = std::thread::spawn({
            let shutdown = Arc::clone(&shutdown);
            move || ctrl.run(rx, shutdown)
        });

        tx.send(HotkeyEvent::Pressed).unwrap();
        std::thread::sleep(Duration::from_millis(100));
        tx.send(HotkeyEvent::Released).unwrap();
        // Mid-tail: preedit should already be cleared, commit should not have happened yet
        std::thread::sleep(Duration::from_millis(40));
        let mid_events = events.lock().unwrap().clone();
        assert!(mid_events.contains(&"PRE:".to_string()));
        assert!(!mid_events.iter().any(|e| e.starts_with("TXT:")));

        // After tail expires: commit lands cleanly once, without re-emitting a finish-time partial
        std::thread::sleep(Duration::from_millis(140));
        shutdown.store(true, Ordering::SeqCst);
        drop(tx);
        handle.join().unwrap().unwrap();

        let ev = events.lock().unwrap().clone();
        let txt_events: Vec<&String> = ev.iter().filter(|e| e.starts_with("TXT:")).collect();
        assert_eq!(txt_events, vec!["TXT:سلام دنیای جدید"]);
        assert!(!ev.contains(&"PRE:سلام دنیای جدید".to_string()));
        assert_eq!(ev.last().map(String::as_str), Some("END"));
    }

    #[test]
    fn repress_during_release_tail_keeps_same_session() {
        let mut cfg = Config::default();
        cfg.asr.mode = AsrMode::Streaming;
        cfg.asr.stream_interval_ms = 40;
        cfg.hotkey.min_hold_ms = 20;
        cfg.hotkey.release_tail_ms = 120;
        cfg.hotkey.key = "RightAlt".into();

        let script = VecDeque::from([
            vec![StreamUpdate::Partial("بخش اول".into())],
            vec![StreamUpdate::Commit("بخش اول و دوم".into())],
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

        let mut ctrl = DictationController::new(cfg, asr, audio, injector, Arc::new(NullNotifier));
        let (tx, rx) = mpsc::channel();
        let shutdown = Arc::new(AtomicBool::new(false));
        let handle = std::thread::spawn({
            let shutdown = Arc::clone(&shutdown);
            move || ctrl.run(rx, shutdown)
        });

        tx.send(HotkeyEvent::Pressed).unwrap();
        std::thread::sleep(Duration::from_millis(80));
        tx.send(HotkeyEvent::Released).unwrap();
        std::thread::sleep(Duration::from_millis(40));
        // Re-press before the 120ms release tail expires
        tx.send(HotkeyEvent::Pressed).unwrap();
        std::thread::sleep(Duration::from_millis(80));
        tx.send(HotkeyEvent::Released).unwrap();
        std::thread::sleep(Duration::from_millis(180));
        shutdown.store(true, Ordering::SeqCst);
        drop(tx);
        handle.join().unwrap().unwrap();

        let ev = events.lock().unwrap().clone();
        assert_eq!(ev.iter().filter(|e| e.as_str() == "BEGIN").count(), 1);
        assert_eq!(ev.iter().filter(|e| e.as_str() == "END").count(), 1);
        assert_eq!(
            ev.iter()
                .filter(|e| e.starts_with("TXT:"))
                .cloned()
                .collect::<Vec<_>>(),
            vec!["TXT:بخش اول و دوم"]
        );
    }

    #[test]
    fn coalesces_partial_burst_and_prevents_replace_duplication() {
        let events = Arc::new(Mutex::new(Vec::new()));
        let mut inj = MockInjector {
            native_preedit: true,
            live_while_held: true,
            events: Arc::clone(&events),
        };
        let mut st = StreamingState {
            session: Box::new(MockSession {
                script: VecDeque::new(),
            }),
            displayed_open: String::new(),
            last_emitted_preedit: String::new(),
            has_native_preedit: false,
            last_open_partial: String::new(),
            has_committed: false,
            pending_commits: Vec::new(),
            total_chars: 0,
            total_samples: 0,
            can_emit_live: true,
        };

        apply_stream_updates(
            &mut inj,
            &mut st,
            vec![
                StreamUpdate::Partial("س".into()),
                StreamUpdate::Partial("سلا".into()),
                StreamUpdate::Partial("سلام".into()),
                StreamUpdate::Commit("سلام.".into()),
                StreamUpdate::Partial(String::new()),
                StreamUpdate::Partial("خوب".into()),
                StreamUpdate::Partial("خوبی".into()),
            ],
            true,
        );

        // Replace after live commits must NOT duplicate already-emitted text
        apply_stream_updates(
            &mut inj,
            &mut st,
            vec![StreamUpdate::Replace("سلام. خوبی".into())],
            false,
        );

        assert_eq!(*events.lock().unwrap(), vec!["TXT:سلام.", "PRE: خوبی"]);
    }

    #[test]
    fn rescues_trailing_partial_when_finish_commits_nothing() {
        let mut cfg = Config::default();
        cfg.asr.mode = AsrMode::Streaming;
        cfg.asr.stream_interval_ms = 40;
        cfg.hotkey.min_hold_ms = 20;
        cfg.hotkey.release_tail_ms = 0;
        cfg.hotkey.key = "RightAlt".into();

        // Streaming pass heard a trailing word, but finish() emitted only empty Partial
        let script = VecDeque::from([
            vec![StreamUpdate::Partial("ممنون".into())],
            vec![StreamUpdate::Partial(String::new())],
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

        let mut ctrl = DictationController::new(cfg, asr, audio, injector, Arc::new(NullNotifier));
        let (tx, rx) = mpsc::channel();
        let shutdown = Arc::new(AtomicBool::new(false));
        let handle = std::thread::spawn({
            let shutdown = Arc::clone(&shutdown);
            move || ctrl.run(rx, shutdown)
        });

        tx.send(HotkeyEvent::Pressed).unwrap();
        std::thread::sleep(Duration::from_millis(100));
        tx.send(HotkeyEvent::Released).unwrap();
        std::thread::sleep(Duration::from_millis(40));
        shutdown.store(true, Ordering::SeqCst);
        drop(tx);
        handle.join().unwrap().unwrap();

        let ev = events.lock().unwrap().clone();
        assert_eq!(
            ev.iter()
                .filter(|e| e.starts_with("TXT:"))
                .cloned()
                .collect::<Vec<_>>(),
            vec!["TXT:ممنون"]
        );
    }
}
