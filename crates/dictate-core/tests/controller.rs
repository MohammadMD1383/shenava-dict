//! Controller behaviour not covered by the unit tests in `controller.rs`:
//! failure paths, deferred commits, duration cap and shutdown.

use std::collections::VecDeque;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{self, Sender};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use dictate_core::controller::compute_text_diff;
use dictate_core::{
    AsrEngine, AsrMode, AsrSession, AudioCapture, AudioDeviceInfo, Config, DictateError,
    DictationController, HotkeyEvent, Notifier, Result, StreamUpdate, TextInjector, Transcript,
};

const WAIT: Duration = Duration::from_secs(10);

type Log = Arc<Mutex<Vec<String>>>;

fn entries(log: &Log) -> Vec<String> {
    log.lock().unwrap().clone()
}

struct Asr {
    /// `None` makes `transcribe` fail.
    reply: Option<&'static str>,
    script: Vec<Vec<StreamUpdate>>,
    pushed: Option<Sender<()>>,
}

impl Default for Asr {
    fn default() -> Self {
        Self {
            reply: Some("hello"),
            script: Vec::new(),
            pushed: None,
        }
    }
}

impl AsrEngine for Asr {
    fn preload(&self) -> Result<()> {
        Ok(())
    }
    fn unload_if_idle(&self, _idle_for: Duration) -> bool {
        false
    }
    fn is_loaded(&self) -> bool {
        true
    }
    fn transcribe(&self, _audio: &[f32], _langs: &[String], _beam: usize) -> Result<Transcript> {
        match self.reply {
            Some(text) => Ok(Transcript {
                text: text.to_string(),
                language: None,
                audio_duration: Duration::ZERO,
                decode_duration: Duration::ZERO,
            }),
            None => Err(DictateError::Model("decode boom".to_string())),
        }
    }
    fn start_session(&self, _langs: &[String], _beam: usize) -> Result<Box<dyn AsrSession>> {
        Ok(Box::new(Session {
            script: self.script.clone().into(),
            pushed: self.pushed.clone(),
        }))
    }
    fn supported_languages(&self) -> Result<Vec<String>> {
        Ok(vec!["en".to_string()])
    }
}

struct Session {
    script: VecDeque<Vec<StreamUpdate>>,
    pushed: Option<Sender<()>>,
}

impl AsrSession for Session {
    fn push(&mut self, _audio: &[f32]) -> Result<Vec<StreamUpdate>> {
        let updates = self.script.pop_front().unwrap_or_default();
        if let Some(tx) = &self.pushed {
            let _ = tx.send(());
        }
        Ok(updates)
    }
    fn finish(&mut self) -> Result<Vec<StreamUpdate>> {
        Ok(self.script.drain(..).flatten().collect())
    }
    fn language(&self) -> String {
        "en".to_string()
    }
}

struct Audio {
    log: Log,
    fail_start: bool,
    fail_stop: bool,
    samples: usize,
}

impl Audio {
    fn new(log: &Log) -> Self {
        Self {
            log: Arc::clone(log),
            fail_start: false,
            fail_stop: false,
            samples: 1600,
        }
    }
}

impl AudioCapture for Audio {
    fn start(&mut self) -> Result<()> {
        self.log.lock().unwrap().push("start".to_string());
        if self.fail_start {
            return Err(DictateError::Audio("no mic".to_string()));
        }
        Ok(())
    }
    fn drain_chunk(&mut self) -> Result<Vec<f32>> {
        Ok(vec![0.1; 160])
    }
    fn stop(&mut self) -> Result<Vec<f32>> {
        self.log.lock().unwrap().push("stop".to_string());
        if self.fail_stop {
            return Err(DictateError::Audio("stream lost".to_string()));
        }
        Ok(vec![0.1; self.samples])
    }
    fn device_info(&self) -> Result<AudioDeviceInfo> {
        Ok(AudioDeviceInfo {
            name: "test".to_string(),
            sample_rate: 16_000,
            channels: 1,
        })
    }
}

struct Injector {
    log: Log,
    fail_inject: bool,
    ended: Option<Sender<()>>,
}

impl Injector {
    fn new(log: &Log) -> Self {
        Self {
            log: Arc::clone(log),
            fail_inject: false,
            ended: None,
        }
    }
}

impl TextInjector for Injector {
    fn backend_name(&self) -> &'static str {
        "test"
    }
    fn begin_session(&mut self) -> Result<()> {
        self.log.lock().unwrap().push("BEGIN".to_string());
        Ok(())
    }
    fn inject_text(&mut self, text: &str) -> Result<()> {
        self.log.lock().unwrap().push(format!("TXT:{text}"));
        if self.fail_inject {
            return Err(DictateError::Injector("refused".to_string()));
        }
        Ok(())
    }
    fn end_session(&mut self) -> Result<()> {
        self.log.lock().unwrap().push("END".to_string());
        if let Some(tx) = &self.ended {
            let _ = tx.send(());
        }
        Ok(())
    }
}

struct Notes(Log);

impl Notifier for Notes {
    fn notify(&self, summary: &str, body: &str) {
        self.0.lock().unwrap().push(format!("{summary}|{body}"));
    }
}

/// Full-context mode with no minimum hold or release tail, so queued events
/// are processed deterministically without sleeping.
fn full_config() -> Config {
    let mut cfg = Config::default();
    cfg.asr.mode = AsrMode::Full;
    cfg.hotkey.min_hold_ms = 0;
    cfg.hotkey.release_tail_ms = 0;
    cfg
}

fn streaming_config(key: &str) -> Config {
    let mut cfg = full_config();
    cfg.asr.mode = AsrMode::Streaming;
    cfg.asr.stream_interval_ms = 40;
    cfg.hotkey.key = key.to_string();
    cfg
}

/// Feeds all `events`, then disconnects, running the controller on this thread.
fn run_queued(
    cfg: Config,
    asr: Asr,
    audio: Audio,
    injector: Injector,
    events: &[HotkeyEvent],
) -> Vec<String> {
    let notes = Log::default();
    let (tx, rx) = mpsc::channel();
    for &event in events {
        tx.send(event).unwrap();
    }
    drop(tx);
    DictationController::new(
        cfg,
        Arc::new(asr),
        Box::new(audio),
        Box::new(injector),
        Arc::new(Notes(Arc::clone(&notes))),
    )
    .run(rx, Arc::new(AtomicBool::new(false)))
    .unwrap();
    entries(&notes)
}

const TAP: [HotkeyEvent; 2] = [HotkeyEvent::Pressed, HotkeyEvent::Released];

#[test]
fn text_diff_edge_cases() {
    assert_eq!(compute_text_diff("", ""), (0, ""));
    assert_eq!(compute_text_diff("", "ab"), (0, "ab"));
    assert_eq!(compute_text_diff("ab", ""), (2, ""));
    assert_eq!(compute_text_diff("abc", "ab"), (1, ""));
    // Counts chars rather than bytes.
    assert_eq!(compute_text_diff("a😀é", "a"), (2, ""));
}

#[test]
fn duplicate_and_stray_events_are_ignored() {
    let (audio, typed) = (Log::default(), Log::default());
    run_queued(
        full_config(),
        Asr::default(),
        Audio::new(&audio),
        Injector::new(&typed),
        &[
            HotkeyEvent::Released,
            HotkeyEvent::Pressed,
            HotkeyEvent::Pressed,
            HotkeyEvent::Released,
            HotkeyEvent::Released,
        ],
    );
    assert_eq!(entries(&audio), ["start", "stop"]);
    assert_eq!(entries(&typed), ["BEGIN", "TXT:hello", "END"]);
}

#[test]
fn microphone_start_failure_notifies_and_records_nothing() {
    let (audio_log, typed) = (Log::default(), Log::default());
    let mut audio = Audio::new(&audio_log);
    audio.fail_start = true;
    let notes = run_queued(
        full_config(),
        Asr::default(),
        audio,
        Injector::new(&typed),
        &TAP,
    );
    assert_eq!(entries(&audio_log), ["start"]);
    assert!(entries(&typed).is_empty());
    assert_eq!(notes.len(), 1);
    assert!(
        notes[0].starts_with("Dictation error|Microphone error"),
        "{notes:?}"
    );
}

#[test]
fn microphone_stop_failure_injects_nothing() {
    let (audio_log, typed) = (Log::default(), Log::default());
    let mut audio = Audio::new(&audio_log);
    audio.fail_stop = true;
    run_queued(
        full_config(),
        Asr::default(),
        audio,
        Injector::new(&typed),
        &TAP,
    );
    assert!(entries(&typed).is_empty());
}

#[test]
fn empty_capture_and_empty_transcript_inject_nothing() {
    let typed = Log::default();
    let mut audio = Audio::new(&Log::default());
    audio.samples = 0;
    run_queued(
        full_config(),
        Asr::default(),
        audio,
        Injector::new(&typed),
        &TAP,
    );
    assert!(entries(&typed).is_empty());

    let mut cfg = full_config();
    cfg.asr.append_space = true;
    let asr = Asr {
        reply: Some(""),
        ..Asr::default()
    };
    run_queued(
        cfg,
        asr,
        Audio::new(&Log::default()),
        Injector::new(&typed),
        &TAP,
    );
    assert!(entries(&typed).is_empty());
}

#[test]
fn transcription_failure_notifies() {
    let typed = Log::default();
    let asr = Asr {
        reply: None,
        ..Asr::default()
    };
    let notes = run_queued(
        full_config(),
        asr,
        Audio::new(&Log::default()),
        Injector::new(&typed),
        &TAP,
    );
    assert!(entries(&typed).is_empty());
    assert_eq!(notes.len(), 1);
    assert!(notes[0].contains("decode boom"), "{notes:?}");
}

#[test]
fn injection_failure_notifies_and_still_ends_the_session() {
    let typed = Log::default();
    let mut injector = Injector::new(&typed);
    injector.fail_inject = true;
    let notes = run_queued(
        full_config(),
        Asr::default(),
        Audio::new(&Log::default()),
        injector,
        &TAP,
    );
    assert_eq!(entries(&typed), ["BEGIN", "TXT:hello", "END"]);
    assert_eq!(notes.len(), 1);
    assert!(
        notes[0].starts_with("Dictation injection failed|"),
        "{notes:?}"
    );
}

#[test]
fn recording_status_notification_is_opt_in() {
    let silent = run_queued(
        full_config(),
        Asr::default(),
        Audio::new(&Log::default()),
        Injector::new(&Log::default()),
        &TAP,
    );
    assert!(silent.is_empty(), "{silent:?}");

    let mut cfg = full_config();
    cfg.notifications.show_recording_status = true;
    let notes = run_queued(
        cfg,
        Asr::default(),
        Audio::new(&Log::default()),
        Injector::new(&Log::default()),
        &TAP,
    );
    assert_eq!(notes.len(), 1);
    assert!(notes[0].starts_with("Listening"), "{notes:?}");
}

fn disconnect_mid_recording() -> (Vec<String>, Vec<String>) {
    let (audio, typed) = (Log::default(), Log::default());
    run_queued(
        full_config(),
        Asr::default(),
        Audio::new(&audio),
        Injector::new(&typed),
        &[HotkeyEvent::Pressed],
    );
    (entries(&audio), entries(&typed))
}

#[test]
fn disconnect_while_recording_releases_the_microphone_without_typing() {
    let (audio, typed) = disconnect_mid_recording();
    assert!(audio.iter().any(|e| e == "stop"), "{audio:?}");
    assert!(
        !typed.is_empty() && typed.iter().all(|e| e == "END"),
        "{typed:?}"
    );
}

#[test]
fn disconnect_while_recording_tears_down_once() {
    let (audio, typed) = disconnect_mid_recording();
    assert_eq!(audio, ["start", "stop"]);
    assert_eq!(typed, ["END"]);
}

#[test]
fn max_duration_finishes_a_recording_that_is_never_released() {
    let (audio, typed) = (Log::default(), Log::default());
    let (ended_tx, ended_rx) = mpsc::channel();
    let mut injector = Injector::new(&typed);
    injector.ended = Some(ended_tx);
    let mut cfg = full_config();
    cfg.hotkey.max_duration_secs = 1;

    let mut ctrl = DictationController::new(
        cfg,
        Arc::new(Asr::default()),
        Box::new(Audio::new(&audio)),
        Box::new(injector),
        Arc::new(Notes(Log::default())),
    );
    let (tx, rx) = mpsc::channel();
    let handle = std::thread::spawn(move || ctrl.run(rx, Arc::new(AtomicBool::new(false))));
    tx.send(HotkeyEvent::Pressed).unwrap();
    ended_rx.recv_timeout(WAIT).unwrap();
    drop(tx);
    handle.join().unwrap().unwrap();

    assert_eq!(entries(&audio), ["start", "stop"]);
    assert_eq!(entries(&typed), ["BEGIN", "TXT:hello", "END"]);
}

/// Presses the hotkey, waits for the first streamed chunk, then lets `then`
/// decide how the recording ends.
fn run_streaming(
    cfg: Config,
    script: Vec<Vec<StreamUpdate>>,
    audio: Audio,
    injector: Injector,
    then: impl FnOnce(Sender<HotkeyEvent>, &AtomicBool) -> Option<Sender<HotkeyEvent>>,
) {
    let (pushed_tx, pushed_rx) = mpsc::channel();
    let asr = Asr {
        script,
        pushed: Some(pushed_tx),
        ..Asr::default()
    };
    let mut ctrl = DictationController::new(
        cfg,
        Arc::new(asr),
        Box::new(audio),
        Box::new(injector),
        Arc::new(Notes(Log::default())),
    );
    let (tx, rx) = mpsc::channel();
    let shutdown = Arc::new(AtomicBool::new(false));
    let handle = std::thread::spawn({
        let shutdown = Arc::clone(&shutdown);
        move || ctrl.run(rx, shutdown)
    });
    tx.send(HotkeyEvent::Pressed).unwrap();
    pushed_rx.recv_timeout(WAIT).unwrap();
    // A sender returned by `then` stays alive until the controller has exited.
    let _open = then(tx, &shutdown);
    handle.join().unwrap().unwrap();
}

fn two_commits() -> Vec<Vec<StreamUpdate>> {
    vec![
        vec![StreamUpdate::Commit("one".to_string())],
        vec![StreamUpdate::Commit("two".to_string())],
    ]
}

/// Releases the key, then disconnects so the controller exits once it has
/// finished the utterance.
fn release(tx: Sender<HotkeyEvent>) -> Option<Sender<HotkeyEvent>> {
    tx.send(HotkeyEvent::Released).unwrap();
    None
}

#[test]
fn bare_modifier_trigger_defers_typing_until_release() {
    let typed = Log::default();
    let mut cfg = streaming_config("RightAlt");
    cfg.asr.append_space = true;
    run_streaming(
        cfg,
        two_commits(),
        Audio::new(&Log::default()),
        Injector::new(&typed),
        |tx, _| {
            assert_eq!(entries(&typed), ["BEGIN"]);
            release(tx)
        },
    );
    assert_eq!(entries(&typed), ["BEGIN", "TXT:one two ", "END"]);
}

#[test]
fn live_commits_are_space_separated_with_optional_trailing_space() {
    let typed = Log::default();
    let mut cfg = streaming_config("F9");
    cfg.asr.append_space = true;
    run_streaming(
        cfg,
        two_commits(),
        Audio::new(&Log::default()),
        Injector::new(&typed),
        |tx, _| release(tx),
    );
    assert_eq!(
        entries(&typed),
        ["BEGIN", "TXT:one", "TXT: two", "TXT: ", "END"]
    );
}

#[test]
fn shutdown_while_recording_releases_microphone_and_injector() {
    let (audio, typed) = (Log::default(), Log::default());
    run_streaming(
        streaming_config("F9"),
        Vec::new(),
        Audio::new(&audio),
        Injector::new(&typed),
        |tx, shutdown| {
            shutdown.store(true, Ordering::SeqCst);
            Some(tx)
        },
    );
    assert_eq!(entries(&audio), ["start", "stop"]);
    assert_eq!(entries(&typed), ["BEGIN", "END"]);
}
