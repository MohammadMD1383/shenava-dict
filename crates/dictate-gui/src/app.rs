use std::path::PathBuf;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc;
use std::time::{Duration, Instant};

use dictate_audio::{CpalAudioCapture, list_input_devices};
use dictate_core::model_manager::{PRESETS, download_preset, resolve_model_paths};
use dictate_core::{
    AsrEngine, AsrMode, AudioCapture, AudioDeviceInfo, Config, KeyName, KeyTrigger, TinyAsrEngine,
};
use dictate_platform::service::{
    ServiceStatus, query_service_status, recent_service_logs, restart_service, set_service_enabled,
    start_service, stop_service,
};
use dictate_platform::{DiagnosticItem, capture_hotkey_native, diagnose_platform};
use gpui::{
    AnyElement, AppContext, ClipboardItem, Context, Entity, FocusHandle, Focusable,
    InteractiveElement, IntoElement, KeyDownEvent, Keystroke, ParentElement, Render, ScrollHandle,
    SharedString, StatefulInteractiveElement, Styled, Window, div, prelude::FluentBuilder, px,
};

use crate::text_input::TextInput;
use crate::theme::{Theme, ThemeMode};
use crate::widgets::{BadgeTone, ButtonVariant, badge, btn, card, keycap, segmented, setting_row, stepper, toggle_switch};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Tab {
    Overview,
    Hotkey,
    Speech,
    AudioInjector,
    TestLab,
    Diagnostics,
}

impl Tab {
    fn all() -> &'static [Tab] {
        &[
            Tab::Overview,
            Tab::Hotkey,
            Tab::Speech,
            Tab::AudioInjector,
            Tab::TestLab,
            Tab::Diagnostics,
        ]
    }

    fn label(self) -> &'static str {
        match self {
            Tab::Overview => "Overview & Service",
            Tab::Hotkey => "Hotkey & Trigger",
            Tab::Speech => "Speech & Models",
            Tab::AudioInjector => "Audio & Injection",
            Tab::TestLab => "Test Lab",
            Tab::Diagnostics => "Diagnostics",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum ToastKind {
    Success,
    Error,
    Info,
}

#[derive(Debug, Clone)]
enum DownloadState {
    Idle,
    Downloading {
        file: String,
        done: u64,
        total: u64,
    },
    Error(String),
}

enum DownloadMsg {
    Progress { file: String, done: u64, total: u64 },
    Done,
    Failed(String),
}

#[derive(Debug, Clone)]
enum MicTestState {
    Idle,
    Recording {
        started_at: Instant,
        level_rms: f32,
    },
    Transcribing,
    Done {
        transcript: String,
        language: String,
        audio_secs: f64,
        decode_ms: u64,
        rtf: f64,
    },
    Error(String),
}

enum MicTestMsg {
    Level(f32),
    Transcribing,
    Done {
        transcript: String,
        language: String,
        audio_secs: f64,
        decode_ms: u64,
        rtf: f64,
    },
    Failed(String),
}

pub struct SettingsApp {
    config_path: PathBuf,
    saved_config: Config,
    draft: Config,
    active_tab: Tab,
    theme_mode: ThemeMode,
    toast: Option<(ToastKind, String)>,

    service_status: ServiceStatus,
    service_busy: bool,
    logs_text: String,

    capturing_hotkey: bool,
    capture_cancel: Option<Arc<AtomicBool>>,

    audio_devices: Vec<AudioDeviceInfo>,
    audio_error: Option<String>,

    diagnostics: Vec<DiagnosticItem>,
    diag_model_ok: std::result::Result<dictate_core::ModelPaths, String>,
    diag_audio_ok: std::result::Result<AudioDeviceInfo, String>,

    model_download: DownloadState,

    mic_test: MicTestState,
    mic_stop_flag: Option<Arc<AtomicBool>>,

    custom_model_input: Entity<TextInput>,
    custom_device_input: Entity<TextInput>,

    focus_handle: FocusHandle,
    content_scroll: ScrollHandle,
}

impl SettingsApp {
    pub fn new(
        cx: &mut Context<Self>,
        config_path: PathBuf,
        initial_config: Config,
        startup_error: Option<String>,
    ) -> Self {
        let theme_mode = ThemeMode::Dark;
        let theme = Theme::from_mode(theme_mode);

        let app_weak = cx.weak_entity();
        let custom_model_input = cx.new(|cx| {
            let mut input = TextInput::new(
                cx,
                initial_config.asr.model.clone(),
                "Preset name or /path/to/model.tzf",
                theme,
            );
            let weak = app_weak.clone();
            input.set_on_change(move |val, cx| {
                let val = val.to_string();
                let _ = weak.update(cx, |this, cx| {
                    this.draft.asr.model = val;
                    cx.notify();
                });
            });
            input
        });

        let app_weak2 = cx.weak_entity();
        let custom_device_input = cx.new(|cx| {
            let mut input = TextInput::new(
                cx,
                initial_config.audio.device.clone(),
                "Leave blank for system default microphone",
                theme,
            );
            let weak = app_weak2.clone();
            input.set_on_change(move |val, cx| {
                let val = val.to_string();
                let _ = weak.update(cx, |this, cx| {
                    this.draft.audio.device = val;
                    cx.notify();
                });
            });
            input
        });

        let toast = startup_error.map(|e| (ToastKind::Error, e));
        let mut app = Self {
            config_path,
            saved_config: initial_config.clone(),
            draft: initial_config,
            active_tab: Tab::Overview,
            theme_mode,
            toast,
            service_status: query_service_status(),
            service_busy: false,
            logs_text: recent_service_logs(40).unwrap_or_else(|e| format!("Logs unavailable: {e}")),
            capturing_hotkey: false,
            capture_cancel: None,
            audio_devices: Vec::new(),
            audio_error: None,
            diagnostics: Vec::new(),
            diag_model_ok: Err("Not checked".to_string()),
            diag_audio_ok: Err("Not checked".to_string()),
            model_download: DownloadState::Idle,
            mic_test: MicTestState::Idle,
            mic_stop_flag: None,
            custom_model_input,
            custom_device_input,
            focus_handle: cx.focus_handle(),
            content_scroll: ScrollHandle::new(),
        };

        app.refresh_audio_devices_sync();
        app.refresh_diagnostics_sync();
        app
    }

    fn theme(&self) -> Theme {
        Theme::from_mode(self.theme_mode)
    }

    fn is_dirty(&self) -> bool {
        self.draft != self.saved_config
    }

    fn sync_text_inputs(&self, cx: &mut Context<Self>) {
        let model = self.draft.asr.model.clone();
        let dev = self.draft.audio.device.clone();
        let theme = self.theme();
        self.custom_model_input.update(cx, |inp, cx| {
            inp.set_theme(theme);
            inp.set_value(model, cx);
        });
        self.custom_device_input.update(cx, |inp, cx| {
            inp.set_theme(theme);
            inp.set_value(dev, cx);
        });
    }

    fn toggle_theme(&mut self, cx: &mut Context<Self>) {
        self.theme_mode = match self.theme_mode {
            ThemeMode::Dark => ThemeMode::Light,
            ThemeMode::Light => ThemeMode::Dark,
        };
        let theme = self.theme();
        self.custom_model_input.update(cx, |inp, cx| {
            inp.set_theme(theme);
            cx.notify();
        });
        self.custom_device_input.update(cx, |inp, cx| {
            inp.set_theme(theme);
            cx.notify();
        });
        cx.notify();
    }

    fn refresh_audio_devices_sync(&mut self) {
        match list_input_devices() {
            Ok(list) => {
                self.audio_devices = list;
                self.audio_error = None;
            }
            Err(e) => {
                self.audio_devices.clear();
                self.audio_error = Some(e.to_string());
            }
        }
    }

    fn refresh_diagnostics_sync(&mut self) {
        self.diag_model_ok = resolve_model_paths(&self.draft.asr.model).map_err(|e| e.to_string());
        self.diag_audio_ok = CpalAudioCapture::new(self.draft.audio.device.clone())
            .and_then(|c| c.device_info())
            .map_err(|e| e.to_string());
        self.diagnostics = diagnose_platform();
    }

    fn refresh_service_sync(&mut self) {
        self.service_status = query_service_status();
        self.logs_text =
            recent_service_logs(40).unwrap_or_else(|e| format!("Logs unavailable: {e}"));
    }

    pub fn save_config(&mut self, restart_after: bool, cx: &mut Context<Self>) {
        if let Err(e) = self.draft.save(&self.config_path) {
            self.toast = Some((ToastKind::Error, format!("Save failed: {e}")));
            cx.notify();
            return;
        }
        self.saved_config = self.draft.clone();
        if restart_after {
            self.run_service_op("Saving & restarting service...", true, cx, || {
                restart_service()
            });
        } else {
            self.toast = Some((
                ToastKind::Success,
                format!("Saved configuration to {}", self.config_path.display()),
            ));
            cx.notify();
        }
    }

    fn discard_changes(&mut self, cx: &mut Context<Self>) {
        self.draft = self.saved_config.clone();
        self.sync_text_inputs(cx);
        self.toast = Some((ToastKind::Info, "Discarded unsaved changes.".to_string()));
        cx.notify();
    }

    fn reset_defaults(&mut self, cx: &mut Context<Self>) {
        self.draft = Config::default();
        self.sync_text_inputs(cx);
        self.toast = Some((
            ToastKind::Info,
            "Loaded default configuration (click Save to apply).".to_string(),
        ));
        cx.notify();
    }

    fn run_service_op(
        &mut self,
        pending_msg: &str,
        saved_too: bool,
        cx: &mut Context<Self>,
        op: impl FnOnce() -> dictate_core::Result<()> + Send + 'static,
    ) {
        if self.service_busy {
            return;
        }
        self.service_busy = true;
        self.toast = Some((ToastKind::Info, pending_msg.to_string()));
        cx.notify();

        let (tx, rx) = mpsc::channel();
        std::thread::spawn(move || {
            let res = op();
            let _ = tx.send(res);
        });

        cx.spawn(async move |this, cx| {
            loop {
                cx.background_executor()
                    .timer(Duration::from_millis(60))
                    .await;
                if let Ok(res) = rx.try_recv() {
                    let _ = this.update(cx, |this, cx| {
                        this.service_busy = false;
                        this.refresh_service_sync();
                        match res {
                            Ok(()) => {
                                let msg = if saved_too {
                                    "Saved configuration and restarted service."
                                } else {
                                    "Service action completed."
                                };
                                this.toast = Some((ToastKind::Success, msg.to_string()));
                            }
                            Err(e) => {
                                this.toast = Some((
                                    ToastKind::Error,
                                    format!("Service operation failed: {e}"),
                                ));
                            }
                        }
                        cx.notify();
                    });
                    break;
                }
            }
        })
        .detach();
    }

    fn start_hotkey_capture(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.capturing_hotkey {
            self.cancel_hotkey_capture(cx);
            return;
        }
        window.focus(&self.focus_handle, cx);
        self.capturing_hotkey = true;
        let cancel = Arc::new(AtomicBool::new(false));
        self.capture_cancel = Some(Arc::clone(&cancel));
        cx.notify();

        let (tx, rx) = mpsc::channel();
        std::thread::spawn(move || {
            let res = capture_hotkey_native(cancel);
            let _ = tx.send(res);
        });

        cx.spawn(async move |this, cx| {
            loop {
                cx.background_executor()
                    .timer(Duration::from_millis(50))
                    .await;
                let still_capturing = this
                    .update(cx, |this, _| this.capturing_hotkey)
                    .unwrap_or(false);
                if !still_capturing {
                    break;
                }
                if let Ok(res) = rx.try_recv() {
                    let _ = this.update(cx, |this, cx| {
                        if !this.capturing_hotkey {
                            return;
                        }
                        this.capturing_hotkey = false;
                        this.capture_cancel = None;
                        match res {
                            Ok(Some(trigger)) => {
                                this.draft.hotkey.key = trigger.to_config_string();
                                this.toast = Some((
                                    ToastKind::Success,
                                    format!("Captured hotkey: {}", this.draft.hotkey.key),
                                ));
                            }
                            Ok(None) => {
                                // Either cancelled or no evdev devices; if GPUI already caught it, capturing_hotkey is false.
                            }
                            Err(e) => {
                                this.toast = Some((
                                    ToastKind::Error,
                                    format!("Hotkey capture error: {e}"),
                                ));
                            }
                        }
                        cx.notify();
                    });
                    break;
                }
            }
        })
        .detach();
    }

    fn cancel_hotkey_capture(&mut self, cx: &mut Context<Self>) {
        self.capturing_hotkey = false;
        if let Some(flag) = self.capture_cancel.take() {
            flag.store(true, Ordering::Relaxed);
        }
        cx.notify();
    }

    fn start_model_download(&mut self, preset_name: String, cx: &mut Context<Self>) {
        if matches!(self.model_download, DownloadState::Downloading { .. }) {
            return;
        }
        self.model_download = DownloadState::Downloading {
            file: preset_name.clone(),
            done: 0,
            total: 1,
        };
        cx.notify();

        let (tx, rx) = mpsc::channel();
        std::thread::spawn(move || {
            let res = download_preset(&preset_name, |file, done, total| {
                let _ = tx.send(DownloadMsg::Progress {
                    file: file.to_string(),
                    done,
                    total,
                });
            });
            match res {
                Ok(_) => {
                    let _ = tx.send(DownloadMsg::Done);
                }
                Err(e) => {
                    let _ = tx.send(DownloadMsg::Failed(e.to_string()));
                }
            }
        });

        cx.spawn(async move |this, cx| {
            loop {
                cx.background_executor()
                    .timer(Duration::from_millis(80))
                    .await;
                let mut finished = false;
                let mut latest_prog: Option<(String, u64, u64)> = None;
                let mut outcome: Option<std::result::Result<(), String>> = None;

                while let Ok(msg) = rx.try_recv() {
                    match msg {
                        DownloadMsg::Progress { file, done, total } => {
                            latest_prog = Some((file, done, total));
                        }
                        DownloadMsg::Done => {
                            outcome = Some(Ok(()));
                            finished = true;
                        }
                        DownloadMsg::Failed(e) => {
                            outcome = Some(Err(e));
                            finished = true;
                        }
                    }
                }

                let ok = this.update(cx, |this, cx| {
                    if let Some((file, done, total)) = latest_prog {
                        this.model_download = DownloadState::Downloading { file, done, total };
                    }
                    if let Some(res) = outcome {
                        match res {
                            Ok(()) => {
                                this.model_download = DownloadState::Idle;
                                this.refresh_diagnostics_sync();
                                this.toast = Some((
                                    ToastKind::Success,
                                    "Model downloaded and SHA-256 verified.".to_string(),
                                ));
                            }
                            Err(e) => {
                                this.model_download = DownloadState::Error(e.clone());
                                this.toast =
                                    Some((ToastKind::Error, format!("Download failed: {e}")));
                            }
                        }
                    }
                    cx.notify();
                });

                if ok.is_err() || finished {
                    break;
                }
            }
        })
        .detach();
    }

    fn toggle_mic_test(&mut self, cx: &mut Context<Self>) {
        if let Some(flag) = self.mic_stop_flag.take() {
            flag.store(true, Ordering::Relaxed);
            self.mic_test = MicTestState::Transcribing;
            cx.notify();
            return;
        }
        if matches!(self.mic_test, MicTestState::Transcribing) {
            return;
        }

        let model_paths = match resolve_model_paths(&self.draft.asr.model) {
            Ok(p) => p,
            Err(e) => {
                self.mic_test = MicTestState::Error(e.to_string());
                cx.notify();
                return;
            }
        };

        let device = self.draft.audio.device.clone();
        let threads = self.draft.asr.threads;
        let mode = self.draft.asr.mode;
        let langs = self.draft.asr.languages.clone();
        let beam = self.draft.asr.beam;

        let stop_flag = Arc::new(AtomicBool::new(false));
        self.mic_stop_flag = Some(Arc::clone(&stop_flag));
        self.mic_test = MicTestState::Recording {
            started_at: Instant::now(),
            level_rms: 0.0,
        };
        cx.notify();

        let (tx, rx) = mpsc::channel();
        std::thread::spawn(move || {
            let mut audio = match CpalAudioCapture::new(device) {
                Ok(a) => a,
                Err(e) => {
                    let _ = tx.send(MicTestMsg::Failed(format!("Audio init failed: {e}")));
                    return;
                }
            };
            if let Err(e) = audio.start() {
                let _ = tx.send(MicTestMsg::Failed(format!("Mic start failed: {e}")));
                return;
            }

            let mut all_samples: Vec<f32> = Vec::new();
            while !stop_flag.load(Ordering::Relaxed) {
                std::thread::sleep(Duration::from_millis(90));
                if let Ok(chunk) = audio.drain_chunk()
                    && !chunk.is_empty()
                {
                    let sum_sq: f32 = chunk.iter().map(|s| s * s).sum();
                    let rms = (sum_sq / chunk.len() as f32).sqrt();
                    all_samples.extend_from_slice(&chunk);
                    let _ = tx.send(MicTestMsg::Level(rms));
                }
            }

            if let Ok(tail) = audio.stop() {
                all_samples.extend_from_slice(&tail);
            }
            let _ = tx.send(MicTestMsg::Transcribing);

            if all_samples.is_empty() {
                let _ = tx.send(MicTestMsg::Failed("No audio samples captured.".to_string()));
                return;
            }

            let engine = TinyAsrEngine::new(model_paths.asr, model_paths.vad, threads, mode);
            match engine.transcribe(&all_samples, &langs, beam) {
                Ok(tr) => {
                    let audio_secs = tr.audio_duration.as_secs_f64();
                    let decode_secs = tr.decode_duration.as_secs_f64();
                    let rtf = if audio_secs > 0.0 {
                        decode_secs / audio_secs
                    } else {
                        0.0
                    };
                    let _ = tx.send(MicTestMsg::Done {
                        transcript: tr.text,
                        language: tr.language.unwrap_or_else(|| "none".to_string()),
                        audio_secs,
                        decode_ms: (decode_secs * 1000.0) as u64,
                        rtf,
                    });
                }
                Err(e) => {
                    let _ = tx.send(MicTestMsg::Failed(format!("Transcription failed: {e}")));
                }
            }
        });

        cx.spawn(async move |this, cx| {
            loop {
                cx.background_executor()
                    .timer(Duration::from_millis(80))
                    .await;
                let mut finished = false;
                let mut last_level: Option<f32> = None;
                let mut transcribing = false;
                let mut final_msg: Option<MicTestMsg> = None;

                while let Ok(msg) = rx.try_recv() {
                    match msg {
                        MicTestMsg::Level(rms) => last_level = Some(rms),
                        MicTestMsg::Transcribing => transcribing = true,
                        m @ MicTestMsg::Done { .. } | m @ MicTestMsg::Failed(_) => {
                            final_msg = Some(m);
                            finished = true;
                        }
                    }
                }

                let ok = this.update(cx, |this, cx| {
                    if let Some(rms) = last_level
                        && let MicTestState::Recording { started_at, .. } = this.mic_test
                    {
                        this.mic_test = MicTestState::Recording {
                            started_at,
                            level_rms: rms,
                        };
                    }
                    if transcribing && !finished {
                        this.mic_test = MicTestState::Transcribing;
                    }
                    if let Some(msg) = final_msg {
                        this.mic_stop_flag = None;
                        match msg {
                            MicTestMsg::Done {
                                transcript,
                                language,
                                audio_secs,
                                decode_ms,
                                rtf,
                            } => {
                                this.mic_test = MicTestState::Done {
                                    transcript,
                                    language,
                                    audio_secs,
                                    decode_ms,
                                    rtf,
                                };
                            }
                            MicTestMsg::Failed(err) => {
                                this.mic_test = MicTestState::Error(err);
                            }
                            _ => {}
                        }
                    }
                    cx.notify();
                });

                if ok.is_err() || finished {
                    break;
                }
            }
        })
        .detach();
    }

    fn handle_root_key_down(
        &mut self,
        ev: &KeyDownEvent,
        _window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.capturing_hotkey {
            if ev.keystroke.key == "escape" && !ev.keystroke.modifiers.modified() {
                self.cancel_hotkey_capture(cx);
                cx.stop_propagation();
                return;
            }
            if let Some(trigger) = gpui_keystroke_to_trigger(&ev.keystroke) {
                self.draft.hotkey.key = trigger.to_config_string();
                self.cancel_hotkey_capture(cx);
                self.toast = Some((
                    ToastKind::Success,
                    format!("Captured hotkey: {}", self.draft.hotkey.key),
                ));
                cx.stop_propagation();
                return;
            }
        }

        if (ev.keystroke.modifiers.control || ev.keystroke.modifiers.platform)
            && ev.keystroke.key == "s"
        {
            self.save_config(false, cx);
            cx.stop_propagation();
        }
    }

    fn render_sidebar(&self, cx: &mut Context<Self>) -> AnyElement {
        let t = self.theme();
        let dot_color = if !self.service_status.supported {
            t.text_muted
        } else if self.service_status.active {
            t.success
        } else if self.service_status.installed {
            t.warning
        } else {
            t.danger
        };

        let mut nav = div().flex().flex_col().gap(px(4.0));
        for &tab in Tab::all() {
            let active = tab == self.active_tab;
            let id: SharedString = format!("nav-{tab:?}").into();
            nav = nav.child(
                div()
                    .id(id)
                    .px(px(12.0))
                    .py(px(9.0))
                    .rounded(px(8.0))
                    .flex()
                    .items_center()
                    .gap(px(10.0))
                    .cursor_pointer()
                    .bg(if active {
                        t.accent_bg
                    } else {
                        gpui::transparent_black()
                    })
                    .text_sm()
                    .font_weight(if active {
                        gpui::FontWeight::SEMIBOLD
                    } else {
                        gpui::FontWeight::MEDIUM
                    })
                    .text_color(if active { t.accent } else { t.text })
                    .when(!active, |d| d.hover(|s| s.bg(t.elevated_bg)))
                    .on_click(cx.listener(move |this, _, _, cx| {
                        this.active_tab = tab;
                        this.content_scroll.set_offset(gpui::point(px(0.0), px(0.0)));
                        if tab == Tab::Diagnostics {
                            this.refresh_diagnostics_sync();
                        } else if tab == Tab::Overview {
                            this.refresh_service_sync();
                        }
                        cx.notify();
                    }))
                    .child(
                        div()
                            .w(px(3.0))
                            .h(px(16.0))
                            .rounded(px(2.0))
                            .bg(if active {
                                t.accent
                            } else {
                                gpui::transparent_black()
                            }),
                    )
                    .child(tab.label()),
            );
        }

        let service_active = self.service_status.active;
        let service_supported = self.service_status.supported && self.service_status.installed;

        div()
            .w(px(252.0))
            .flex_shrink_0()
            .h_full()
            .bg(t.sidebar_bg)
            .border_r_1()
            .border_color(t.border)
            .p(px(14.0))
            .flex()
            .flex_col()
            .justify_between()
            .child(
                div()
                    .flex()
                    .flex_col()
                    .gap(px(14.0))
                    .child(
                        div()
                            .px(px(6.0))
                            .flex()
                            .items_center()
                            .justify_between()
                            .gap(px(8.0))
                            .child(
                                div()
                                    .flex_1()
                                    .min_w(px(0.0))
                                    .flex()
                                    .flex_col()
                                    .child(
                                        div()
                                            .text_base()
                                            .font_weight(gpui::FontWeight::BOLD)
                                            .text_color(t.text)
                                            .child("Shenava Dictation"),
                                    )
                                    .child(
                                        div()
                                            .text_xs()
                                            .text_color(t.text_muted)
                                            .child("Offline Persian + English"),
                                    ),
                            )
                            .child(badge(
                                concat!("v", env!("CARGO_PKG_VERSION")),
                                BadgeTone::Neutral,
                                t,
                            )),
                    )
                    .child(
                        div()
                            .p(px(10.0))
                            .rounded(px(10.0))
                            .bg(t.card_bg)
                            .border_1()
                            .border_color(t.border)
                            .flex()
                            .items_center()
                            .justify_between()
                            .gap(px(8.0))
                            .child(
                                div()
                                    .flex()
                                    .items_center()
                                    .gap(px(8.0))
                                    .child(div().w(px(9.0)).h(px(9.0)).rounded(px(5.0)).bg(dot_color))
                                    .child(
                                        div()
                                            .text_xs()
                                            .font_weight(gpui::FontWeight::MEDIUM)
                                            .text_color(t.text)
                                            .child(self.service_status.state_label.clone()),
                                    ),
                            )
                            .when(service_supported, |d| {
                                d.child(btn(
                                    "sidebar-svc-toggle",
                                    if service_active { "Stop" } else { "Start" },
                                    ButtonVariant::Secondary,
                                    self.service_busy,
                                    t,
                                    cx.listener(move |this, _, _, cx| {
                                        if service_active {
                                            this.run_service_op(
                                                "Stopping service...",
                                                false,
                                                cx,
                                                stop_service,
                                            );
                                        } else {
                                            this.run_service_op(
                                                "Starting service...",
                                                false,
                                                cx,
                                                start_service,
                                            );
                                        }
                                    }),
                                ))
                            }),
                    )
                    .child(nav),
            )
            .child(
                div()
                    .flex()
                    .flex_col()
                    .gap(px(8.0))
                    .pt(px(10.0))
                    .border_t_1()
                    .border_color(t.border)
                    .child(btn(
                        "theme-toggle",
                        match self.theme_mode {
                            ThemeMode::Dark => "Switch to Light Mode",
                            ThemeMode::Light => "Switch to Dark Mode",
                        },
                        ButtonVariant::Secondary,
                        false,
                        t,
                        cx.listener(|this, _, _, cx| this.toggle_theme(cx)),
                    ))
                    .child(
                        div()
                            .px(px(4.0))
                            .text_xs()
                            .text_color(t.text_muted)
                            .child(
                                self.config_path
                                    .file_name()
                                    .and_then(|n| n.to_str())
                                    .unwrap_or("config.toml")
                                    .to_string(),
                            ),
                    ),
            )
            .into_any_element()
    }

    fn render_overview(&self, cx: &mut Context<Self>) -> AnyElement {
        let t = self.theme();
        let st = &self.service_status;

        let status_tone = if !st.supported {
            BadgeTone::Neutral
        } else if st.active {
            BadgeTone::Success
        } else if st.installed {
            BadgeTone::Warning
        } else {
            BadgeTone::Danger
        };

        let service_card = card(
            t,
            "Background Service",
            Some("Manage the systemd user daemon (shenava-dict.service)"),
            div()
                .flex()
                .flex_col()
                .gap(px(12.0))
                .child(
                    div()
                        .flex()
                        .items_center()
                        .justify_between()
                        .gap(px(12.0))
                        .child(
                            div()
                                .flex_1()
                                .min_w(px(0.0))
                                .flex()
                                .items_center()
                                .gap(px(10.0))
                                .child(badge(st.state_label.clone(), status_tone, t))
                                .child(
                                    div()
                                        .flex_1()
                                        .min_w(px(0.0))
                                        .text_xs()
                                        .text_color(t.text_muted)
                                        .child(st.detail.clone()),
                                ),
                        )
                        .child(
                            div()
                                .flex_shrink_0()
                                .flex()
                                .items_center()
                                .gap(px(8.0))
                                .child(btn(
                                    "svc-refresh",
                                    "Refresh",
                                    ButtonVariant::Ghost,
                                    self.service_busy,
                                    t,
                                    cx.listener(|this, _, _, cx| {
                                        this.refresh_service_sync();
                                        cx.notify();
                                    }),
                                ))
                                .when(st.supported && st.installed, |d| {
                                    d.child(btn(
                                        "svc-start",
                                        "Start",
                                        ButtonVariant::Secondary,
                                        self.service_busy || st.active,
                                        t,
                                        cx.listener(|this, _, _, cx| {
                                            this.run_service_op(
                                                "Starting service...",
                                                false,
                                                cx,
                                                start_service,
                                            );
                                        }),
                                    ))
                                    .child(btn(
                                        "svc-stop",
                                        "Stop",
                                        ButtonVariant::Secondary,
                                        self.service_busy || !st.active,
                                        t,
                                        cx.listener(|this, _, _, cx| {
                                            this.run_service_op(
                                                "Stopping service...",
                                                false,
                                                cx,
                                                stop_service,
                                            );
                                        }),
                                    ))
                                    .child(btn(
                                        "svc-restart",
                                        "Restart",
                                        ButtonVariant::Primary,
                                        self.service_busy,
                                        t,
                                        cx.listener(|this, _, _, cx| {
                                            this.run_service_op(
                                                "Restarting service...",
                                                false,
                                                cx,
                                                restart_service,
                                            );
                                        }),
                                    ))
                                }),
                        ),
                )
                .when(st.supported && st.installed, |d| {
                    let enabled = st.enabled;
                    d.child(setting_row(
                        t,
                        "Auto-start on login",
                        "Enable shenava-dict.service for your graphical session",
                        toggle_switch(
                            "svc-autostart",
                            enabled,
                            t,
                            cx.listener(move |this, _, _, cx| {
                                let next = !enabled;
                                this.run_service_op(
                                    if next {
                                        "Enabling auto-start..."
                                    } else {
                                        "Disabling auto-start..."
                                    },
                                    false,
                                    cx,
                                    move || set_service_enabled(next),
                                );
                            }),
                        ),
                    ))
                }),
        );

        let key_chips = self.render_keycaps(&self.draft.hotkey.key);
        let model_badge = if self.diag_model_ok.is_ok() {
            badge("Model Ready", BadgeTone::Success, t)
        } else {
            badge("Model Missing", BadgeTone::Warning, t)
        };
        let mic_label = if self.draft.audio.device.trim().is_empty() {
            "System Default".to_string()
        } else {
            self.draft.audio.device.clone()
        };

        let quick_grid = div()
            .w_full()
            .grid()
            .grid_cols(2)
            .gap(px(12.0))
            .child(card(
                t,
                "Press-and-Hold Hotkey",
                Some("Hold while speaking, release to finish"),
                div().flex().items_center().gap(px(8.0)).child(key_chips),
            ))
            .child(card(
                t,
                "Speech Mode & Languages",
                Some("Current transcription pipeline"),
                div()
                    .flex()
                    .items_center()
                    .gap(px(8.0))
                    .child(badge(
                        match self.draft.asr.mode {
                            AsrMode::Streaming => "Streaming",
                            AsrMode::Full => "Full Pass",
                        },
                        BadgeTone::Accent,
                        t,
                    ))
                    .child(
                        div()
                            .text_xs()
                            .text_color(t.text)
                            .child(self.draft.asr.languages.join(" → ")),
                    ),
            ))
            .child(card(
                t,
                "ASR Model",
                Some(&self.draft.asr.model),
                div().flex().items_center().gap(px(8.0)).child(model_badge),
            ))
            .child(card(
                t,
                "Microphone & Injector",
                Some(&format!("Injector backend: {}", self.draft.injector.backend)),
                div()
                    .text_xs()
                    .font_weight(gpui::FontWeight::MEDIUM)
                    .text_color(t.text)
                    .child(mic_label),
            ));

        let logs_text = self.logs_text.clone();
        let logs_card = card(
            t,
            "Recent Daemon Logs",
            Some("Last 40 lines from journalctl --user -u shenava-dict.service"),
            div()
                .flex()
                .flex_col()
                .gap(px(10.0))
                .child(
                    div()
                        .flex()
                        .items_center()
                        .gap(px(8.0))
                        .child(btn(
                            "logs-refresh",
                            "Refresh Logs",
                            ButtonVariant::Secondary,
                            false,
                            t,
                            cx.listener(|this, _, _, cx| {
                                this.refresh_service_sync();
                                cx.notify();
                            }),
                        ))
                        .child(btn(
                            "logs-copy",
                            "Copy Logs",
                            ButtonVariant::Secondary,
                            false,
                            t,
                            cx.listener(move |this, _, _, cx| {
                                cx.write_to_clipboard(ClipboardItem::new_string(logs_text.clone()));
                                this.toast =
                                    Some((ToastKind::Info, "Copied logs to clipboard.".to_string()));
                                cx.notify();
                            }),
                        )),
                )
                .child(
                    div()
                        .id("logs-scroll")
                        .w_full()
                        .max_h(px(220.0))
                        .p(px(12.0))
                        .rounded(px(8.0))
                        .bg(t.input_bg)
                        .border_1()
                        .border_color(t.border)
                        .overflow_y_scroll()
                        .text_xs()
                        .text_color(t.text_muted)
                        .child(self.logs_text.clone()),
                ),
        );

        div()
            .flex()
            .flex_col()
            .gap(px(16.0))
            .child(service_card)
            .child(quick_grid)
            .child(logs_card)
            .into_any_element()
    }

    fn render_keycaps(&self, spec: &str) -> AnyElement {
        let t = self.theme();
        let parts: Vec<&str> = spec.split('+').map(str::trim).filter(|s| !s.is_empty()).collect();
        let mut row = div().flex().items_center().gap(px(6.0));
        for (i, part) in parts.iter().enumerate() {
            if i > 0 {
                row = row.child(div().text_xs().text_color(t.text_muted).child("+"));
            }
            row = row.child(keycap((*part).to_string(), t));
        }
        row.into_any_element()
    }

    fn render_hotkey(&self, cx: &mut Context<Self>) -> AnyElement {
        let t = self.theme();
        let portal_bare_mod_warn = self.draft.hotkey.backend.eq_ignore_ascii_case("portal")
            && self
                .draft
                .parsed_hotkey()
                .map(|tr| tr.is_bare_modifier())
                .unwrap_or(false);

        let presets = ["RightAlt", "RightCtrl", "F9", "Pause", "Super+Space", "Ctrl+Alt+D"];
        let mut preset_row = div().flex().flex_wrap().gap(px(8.0));
        for (idx, preset) in presets.iter().enumerate() {
            let active = self.draft.hotkey.key.eq_ignore_ascii_case(preset);
            let p = (*preset).to_string();
            preset_row = preset_row.child(btn(
                SharedString::from(format!("hk-preset-{idx}")),
                *preset,
                if active {
                    ButtonVariant::Primary
                } else {
                    ButtonVariant::Secondary
                },
                false,
                t,
                cx.listener(move |this, _, _, cx| {
                    this.cancel_hotkey_capture(cx);
                    this.draft.hotkey.key = p.clone();
                    cx.notify();
                }),
            ));
        }

        let trigger_card = card(
            t,
            "Press-and-Hold Trigger",
            Some("Hold this key or shortcut while speaking; release to finish."),
            div()
                .flex()
                .flex_col()
                .gap(px(14.0))
                .child(
                    div()
                        .p(px(14.0))
                        .rounded(px(10.0))
                        .bg(t.input_bg)
                        .border_1()
                        .border_color(if self.capturing_hotkey {
                            t.accent
                        } else {
                            t.border
                        })
                        .flex()
                        .items_center()
                        .justify_between()
                        .gap(px(12.0))
                        .child(if self.capturing_hotkey {
                            div()
                                .text_sm()
                                .font_weight(gpui::FontWeight::MEDIUM)
                                .text_color(t.accent)
                                .child("Press any key or modifier combo now (Esc to cancel)...")
                                .into_any_element()
                        } else {
                            self.render_keycaps(&self.draft.hotkey.key)
                        })
                        .child(btn(
                            "capture-hotkey",
                            if self.capturing_hotkey {
                                "Cancel Capture"
                            } else {
                                "Record Hotkey…"
                            },
                            if self.capturing_hotkey {
                                ButtonVariant::Danger
                            } else {
                                ButtonVariant::Primary
                            },
                            false,
                            t,
                            cx.listener(|this, _, window, cx| {
                                this.start_hotkey_capture(window, cx);
                            }),
                        )),
                )
                .child(
                    div()
                        .flex()
                        .flex_col()
                        .gap(px(6.0))
                        .child(
                            div()
                                .text_xs()
                                .font_weight(gpui::FontWeight::MEDIUM)
                                .text_color(t.text_muted)
                                .child("Quick Presets"),
                        )
                        .child(preset_row),
                )
                .when(portal_bare_mod_warn, |d| {
                    d.child(
                        div()
                            .p(px(12.0))
                            .rounded(px(8.0))
                            .bg(t.warning_bg)
                            .border_1()
                            .border_color(t.warning)
                            .text_xs()
                            .text_color(t.warning)
                            .child(
                                "Note: XDG GlobalShortcuts portal does not support bare modifiers like RightAlt. Use Auto/evdev or pick a combo like Super+Space or F9.",
                            ),
                    )
                }),
        );

        let backend_card = card(
            t,
            "Hotkey Listener Backend & Timing",
            Some("Configure how key presses are detected and filtered."),
            div()
                .flex()
                .flex_col()
                .gap(px(8.0))
                .child(setting_row(
                    t,
                    "Listener Backend",
                    "Auto prefers evdev (/dev/input) and falls back to XDG GlobalShortcuts portal",
                    segmented(
                        "hk-backend",
                        &[
                            ("Auto", "auto".to_string()),
                            ("evdev", "evdev".to_string()),
                            ("Portal", "portal".to_string()),
                        ],
                        &self.draft.hotkey.backend.to_ascii_lowercase(),
                        t,
                        cx.listener(|this, val: &String, _, cx| {
                            this.draft.hotkey.backend = val.clone();
                            cx.notify();
                        }),
                    ),
                ))
                .child(setting_row(
                    t,
                    "Minimum Hold Duration",
                    "Ignore quick accidental taps shorter than this threshold",
                    stepper(
                        "hk-min-hold",
                        self.draft.hotkey.min_hold_ms,
                        0,
                        1000,
                        25,
                        format!("{} ms", self.draft.hotkey.min_hold_ms),
                        t,
                        cx.listener(|this, v, _, cx| {
                            this.draft.hotkey.min_hold_ms = *v;
                            cx.notify();
                        }),
                    ),
                ))
                .child(setting_row(
                    t,
                    "Release Tail Buffer",
                    "Keep recording briefly after key release to catch trailing words and audio latency",
                    stepper(
                        "hk-release-tail",
                        self.draft.hotkey.release_tail_ms,
                        0,
                        1500,
                        20,
                        format!("{} ms", self.draft.hotkey.release_tail_ms),
                        t,
                        cx.listener(|this, v, _, cx| {
                            this.draft.hotkey.release_tail_ms = *v;
                            cx.notify();
                        }),
                    ),
                ))
                .child(setting_row(
                    t,
                    "Max Recording Duration",
                    "Optional safety cap on a single press-and-hold utterance (0 = unlimited)",
                    div()
                        .flex()
                        .items_center()
                        .gap(px(8.0))
                        .when(self.draft.hotkey.max_duration_secs > 0, |d| {
                            d.child(btn(
                                "hk-max-dur-unlimited",
                                "Unlimited",
                                ButtonVariant::Secondary,
                                false,
                                t,
                                cx.listener(|this, _, _, cx| {
                                    this.draft.hotkey.max_duration_secs = 0;
                                    cx.notify();
                                }),
                            ))
                        })
                        .child(stepper(
                            "hk-max-dur",
                            self.draft.hotkey.max_duration_secs,
                            0,
                            300,
                            5,
                            if self.draft.hotkey.max_duration_secs == 0 {
                                "Unlimited".to_string()
                            } else {
                                format!("{} s", self.draft.hotkey.max_duration_secs)
                            },
                            t,
                            cx.listener(|this, v, _, cx| {
                                this.draft.hotkey.max_duration_secs = *v;
                                cx.notify();
                            }),
                        ))
                        .into_any_element(),
                )),
        );

        div()
            .flex()
            .flex_col()
            .gap(px(16.0))
            .child(trigger_card)
            .child(backend_card)
            .into_any_element()
    }

    fn render_speech(&self, cx: &mut Context<Self>) -> AnyElement {
        let t = self.theme();

        let mode_card = card(
            t,
            "Dictation Mode",
            Some("Choose live streaming words as you speak or single-pass transcription on release."),
            div()
                .grid()
                .grid_cols(2)
                .gap(px(10.0))
                .child(self.render_mode_option(
                    "mode-streaming",
                    AsrMode::Streaming,
                    "Streaming (Recommended)",
                    "Types words live while holding the key and auto-corrects context in place.",
                    cx,
                ))
                .child(self.render_mode_option(
                    "mode-full",
                    AsrMode::Full,
                    "Full Pass",
                    "Records while held, then transcribes the complete utterance on release.",
                    cx,
                )),
        );

        let has_fa = self.draft.asr.languages.iter().any(|l| l == "fa");
        let has_en = self.draft.asr.languages.iter().any(|l| l == "en");

        let lang_card = card(
            t,
            "Languages & Priority",
            Some("Enable Persian and/or English. Priority order guides mixed-speech detection."),
            div()
                .flex()
                .items_center()
                .justify_between()
                .gap(px(12.0))
                .child(
                    div()
                        .flex()
                        .items_center()
                        .gap(px(8.0))
                        .child(btn(
                            "lang-fa",
                            if has_fa { "✓ Persian (fa)" } else { "Persian (fa)" },
                            if has_fa {
                                ButtonVariant::Primary
                            } else {
                                ButtonVariant::Secondary
                            },
                            has_fa && self.draft.asr.languages.len() <= 1,
                            t,
                            cx.listener(move |this, _, _, cx| {
                                if let Some(pos) =
                                    this.draft.asr.languages.iter().position(|l| l == "fa")
                                {
                                    if this.draft.asr.languages.len() > 1 {
                                        this.draft.asr.languages.remove(pos);
                                    }
                                } else {
                                    this.draft.asr.languages.push("fa".to_string());
                                }
                                cx.notify();
                            }),
                        ))
                        .child(btn(
                            "lang-en",
                            if has_en { "✓ English (en)" } else { "English (en)" },
                            if has_en {
                                ButtonVariant::Primary
                            } else {
                                ButtonVariant::Secondary
                            },
                            has_en && self.draft.asr.languages.len() <= 1,
                            t,
                            cx.listener(move |this, _, _, cx| {
                                if let Some(pos) =
                                    this.draft.asr.languages.iter().position(|l| l == "en")
                                {
                                    if this.draft.asr.languages.len() > 1 {
                                        this.draft.asr.languages.remove(pos);
                                    }
                                } else {
                                    this.draft.asr.languages.push("en".to_string());
                                }
                                cx.notify();
                            }),
                        )),
                )
                .child(
                    div()
                        .flex()
                        .items_center()
                        .gap(px(10.0))
                        .child(
                            div()
                                .text_xs()
                                .text_color(t.text_muted)
                                .child(format!("Order: {}", self.draft.asr.languages.join(" → "))),
                        )
                        .when(self.draft.asr.languages.len() >= 2, |d| {
                            d.child(btn(
                                "lang-swap",
                                "Swap Priority",
                                ButtonVariant::Secondary,
                                false,
                                t,
                                cx.listener(|this, _, _, cx| {
                                    this.draft.asr.languages.reverse();
                                    cx.notify();
                                }),
                            ))
                        }),
                ),
        );

        let mut preset_list = div().flex().flex_col().gap(px(8.0));
        for (idx, preset) in PRESETS.iter().enumerate() {
            let is_selected = self.draft.asr.model.eq_ignore_ascii_case(preset.name);
            let installed = resolve_model_paths(preset.name).is_ok();
            let pname = preset.name.to_string();
            let pname_dl = pname.clone();
            let downloading = matches!(self.model_download, DownloadState::Downloading { .. });

            preset_list = preset_list.child(
                div()
                    .p(px(12.0))
                    .rounded(px(10.0))
                    .bg(t.input_bg)
                    .border_1()
                    .border_color(if is_selected { t.accent } else { t.border })
                    .flex()
                    .items_center()
                    .justify_between()
                    .gap(px(12.0))
                    .child(
                        div()
                            .flex_1()
                            .min_w(px(0.0))
                            .flex()
                            .flex_col()
                            .gap(px(4.0))
                            .child(
                                div()
                                    .flex()
                                    .items_center()
                                    .gap(px(8.0))
                                    .child(
                                        div()
                                            .text_sm()
                                            .font_weight(gpui::FontWeight::SEMIBOLD)
                                            .text_color(t.text)
                                            .child(preset.name),
                                    )
                                    .child(if installed {
                                        badge("Installed", BadgeTone::Success, t)
                                    } else {
                                        badge("Not Downloaded", BadgeTone::Warning, t)
                                    }),
                            )
                            .child(
                                div()
                                    .text_xs()
                                    .text_color(t.text_muted)
                                    .child(preset.description),
                            ),
                    )
                    .child(
                        div()
                            .flex_shrink_0()
                            .flex()
                            .items_center()
                            .gap(px(8.0))
                            .child(btn(
                                SharedString::from(format!("preset-select-{idx}")),
                                if is_selected { "Selected" } else { "Use Preset" },
                                if is_selected {
                                    ButtonVariant::Primary
                                } else {
                                    ButtonVariant::Secondary
                                },
                                is_selected,
                                t,
                                cx.listener(move |this, _, _, cx| {
                                    this.draft.asr.model = pname.clone();
                                    this.sync_text_inputs(cx);
                                    this.refresh_diagnostics_sync();
                                    cx.notify();
                                }),
                            ))
                            .child(btn(
                                SharedString::from(format!("preset-dl-{idx}")),
                                if installed {
                                    "Verify / Repair"
                                } else {
                                    "Download (~34 MB)"
                                },
                                ButtonVariant::Secondary,
                                downloading,
                                t,
                                cx.listener(move |this, _, _, cx| {
                                    this.start_model_download(pname_dl.clone(), cx);
                                }),
                            )),
                    ),
            );
        }

        let dl_bar = match &self.model_download {
            DownloadState::Downloading { file, done, total } => {
                let frac = if *total > 0 {
                    (*done as f32 / *total as f32).clamp(0.0, 1.0)
                } else {
                    0.0
                };
                Some(
                    div()
                        .flex()
                        .flex_col()
                        .gap(px(6.0))
                        .child(
                            div()
                                .text_xs()
                                .text_color(t.accent)
                                .child(format!(
                                    "Downloading {file}: {:.1} / {:.1} MiB ({:.0}%)",
                                    *done as f64 / (1024.0 * 1024.0),
                                    *total as f64 / (1024.0 * 1024.0),
                                    frac * 100.0
                                )),
                        )
                        .child(
                            div()
                                .w_full()
                                .h(px(6.0))
                                .rounded(px(3.0))
                                .bg(t.elevated_bg)
                                .child(
                                    div()
                                        .h_full()
                                        .w(gpui::relative(frac))
                                        .rounded(px(3.0))
                                        .bg(t.accent),
                                ),
                        )
                        .into_any_element(),
                )
            }
            DownloadState::Error(err) => Some(
                div()
                    .text_xs()
                    .text_color(t.danger)
                    .child(format!("Download error: {err}"))
                    .into_any_element(),
            ),
            DownloadState::Idle => None,
        };

        let model_card = card(
            t,
            "ASR Model",
            Some("Select a built-in preset or specify a custom .tzf / .tzf.gz file path."),
            div()
                .flex()
                .flex_col()
                .gap(px(12.0))
                .child(preset_list)
                .when_some(dl_bar, |d, bar| d.child(bar))
                .child(
                    div()
                        .flex()
                        .flex_col()
                        .gap(px(6.0))
                        .child(
                            div()
                                .text_xs()
                                .font_weight(gpui::FontWeight::MEDIUM)
                                .text_color(t.text_muted)
                                .child("Active Model Preset or Custom Path"),
                        )
                        .child(self.custom_model_input.clone()),
                ),
        );

        let idle_presets: &[(&str, u64)] = &[
            ("Never", 0),
            ("1m", 60),
            ("5m", 300),
            ("15m", 900),
            ("30m", 1800),
        ];

        let tuning_card = card(
            t,
            "Engine & Memory Tuning",
            Some("Balance latency, accuracy, CPU threads, and RAM usage."),
            div()
                .flex()
                .flex_col()
                .gap(px(8.0))
                .child(setting_row(
                    t,
                    "Streaming Interval",
                    "How often live audio chunks are decoded while holding the key (40–1000 ms)",
                    stepper(
                        "asr-interval",
                        self.draft.asr.stream_interval_ms,
                        40,
                        1000,
                        20,
                        format!("{} ms", self.draft.asr.stream_interval_ms),
                        t,
                        cx.listener(|this, v, _, cx| {
                            this.draft.asr.stream_interval_ms = *v;
                            cx.notify();
                        }),
                    ),
                ))
                .child(setting_row(
                    t,
                    "Beam Width",
                    "1 = fastest greedy decoding, 4 = balanced default, 8 = highest accuracy",
                    segmented(
                        "asr-beam",
                        &[("1", 1), ("2", 2), ("4", 4), ("6", 6), ("8", 8)],
                        &self.draft.asr.beam,
                        t,
                        cx.listener(|this, v: &usize, _, cx| {
                            this.draft.asr.beam = *v;
                            cx.notify();
                        }),
                    ),
                ))
                .child(setting_row(
                    t,
                    "Worker Threads",
                    "CPU threads for tinyasr inference (0 = auto-detect up to 2)",
                    stepper(
                        "asr-threads",
                        self.draft.asr.threads as u64,
                        0,
                        16,
                        1,
                        if self.draft.asr.threads == 0 {
                            "Auto".to_string()
                        } else {
                            self.draft.asr.threads.to_string()
                        },
                        t,
                        cx.listener(|this, v, _, cx| {
                            this.draft.asr.threads = *v as usize;
                            cx.notify();
                        }),
                    ),
                ))
                .child(setting_row(
                    t,
                    "Idle Model Unload",
                    "Free ~34–60 MB RAM after inactivity; reloads automatically on next press",
                    segmented(
                        "asr-idle",
                        idle_presets,
                        &self.draft.asr.idle_unload_secs,
                        t,
                        cx.listener(|this, v: &u64, _, cx| {
                            this.draft.asr.idle_unload_secs = *v;
                            cx.notify();
                        }),
                    ),
                ))
                .child(setting_row(
                    t,
                    "Append Trailing Space",
                    "Automatically insert a space after each dictated utterance",
                    toggle_switch(
                        "asr-append-space",
                        self.draft.asr.append_space,
                        t,
                        cx.listener(|this, _, _, cx| {
                            this.draft.asr.append_space = !this.draft.asr.append_space;
                            cx.notify();
                        }),
                    ),
                )),
        );

        div()
            .flex()
            .flex_col()
            .gap(px(16.0))
            .child(mode_card)
            .child(lang_card)
            .child(model_card)
            .child(tuning_card)
            .into_any_element()
    }

    fn render_mode_option(
        &self,
        id: &'static str,
        mode: AsrMode,
        title: &'static str,
        desc: &'static str,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let t = self.theme();
        let active = self.draft.asr.mode == mode;
        div()
            .id(id)
            .p(px(14.0))
            .rounded(px(10.0))
            .bg(if active { t.accent_bg } else { t.input_bg })
            .border_1()
            .border_color(if active { t.accent } else { t.border })
            .cursor_pointer()
            .on_click(cx.listener(move |this, _, _, cx| {
                this.draft.asr.mode = mode;
                cx.notify();
            }))
            .flex()
            .flex_col()
            .gap(px(4.0))
            .child(
                div()
                    .text_sm()
                    .font_weight(gpui::FontWeight::SEMIBOLD)
                    .text_color(if active { t.accent } else { t.text })
                    .child(title),
            )
            .child(div().text_xs().text_color(t.text_muted).child(desc))
            .into_any_element()
    }

    fn render_audio_injector(&self, cx: &mut Context<Self>) -> AnyElement {
        let t = self.theme();

        let is_default_selected = self.draft.audio.device.trim().is_empty();
        let mut device_list = div().flex().flex_col().gap(px(6.0)).child(
            div()
                .id("mic-default")
                .p(px(10.0))
                .rounded(px(8.0))
                .bg(if is_default_selected {
                    t.accent_bg
                } else {
                    t.input_bg
                })
                .border_1()
                .border_color(if is_default_selected {
                    t.accent
                } else {
                    t.border
                })
                .cursor_pointer()
                .on_click(cx.listener(|this, _, _, cx| {
                    this.draft.audio.device.clear();
                    this.sync_text_inputs(cx);
                    cx.notify();
                }))
                .flex()
                .items_center()
                .justify_between()
                .child(
                    div()
                        .text_xs()
                        .font_weight(gpui::FontWeight::SEMIBOLD)
                        .text_color(t.text)
                        .child("System Default Microphone"),
                )
                .when(is_default_selected, |d| {
                    d.child(badge("Selected", BadgeTone::Accent, t))
                }),
        );

        for (idx, dev) in self.audio_devices.iter().enumerate() {
            let selected = !self.draft.audio.device.trim().is_empty()
                && dev
                    .name
                    .to_ascii_lowercase()
                    .contains(&self.draft.audio.device.trim().to_ascii_lowercase());
            let dev_name = dev.name.clone();
            let detail = if dev.sample_rate > 0 {
                format!("{} Hz, {} ch", dev.sample_rate, dev.channels)
            } else {
                "Default config unavailable".to_string()
            };

            device_list = device_list.child(
                div()
                    .id(SharedString::from(format!("mic-dev-{idx}")))
                    .p(px(10.0))
                    .rounded(px(8.0))
                    .bg(if selected { t.accent_bg } else { t.input_bg })
                    .border_1()
                    .border_color(if selected { t.accent } else { t.border })
                    .cursor_pointer()
                    .on_click(cx.listener(move |this, _, _, cx| {
                        this.draft.audio.device = dev_name.clone();
                        this.sync_text_inputs(cx);
                        cx.notify();
                    }))
                    .flex()
                    .items_center()
                    .justify_between()
                    .gap(px(8.0))
                    .child(
                        div()
                            .flex_1()
                            .min_w(px(0.0))
                            .flex()
                            .flex_col()
                            .gap(px(2.0))
                            .child(
                                div()
                                    .text_xs()
                                    .font_weight(gpui::FontWeight::MEDIUM)
                                    .text_color(t.text)
                                    .child(dev.name.clone()),
                            )
                            .child(div().text_xs().text_color(t.text_muted).child(detail)),
                    )
                    .when(selected, |d| {
                        d.child(badge("Matched", BadgeTone::Accent, t))
                    }),
            );
        }

        let audio_card = card(
            t,
            "Microphone Input",
            Some("Microphone stream is opened ONLY while you hold the dictation hotkey."),
            div()
                .flex()
                .flex_col()
                .gap(px(10.0))
                .child(
                    div()
                        .flex()
                        .items_center()
                        .justify_between()
                        .gap(px(12.0))
                        .child(
                            div()
                                .text_xs()
                                .text_color(t.text_muted)
                                .child(format!("{} input device(s) detected", self.audio_devices.len())),
                        )
                        .child(btn(
                            "mic-refresh",
                            "Refresh Microphones",
                            ButtonVariant::Secondary,
                            false,
                            t,
                            cx.listener(|this, _, _, cx| {
                                this.refresh_audio_devices_sync();
                                cx.notify();
                            }),
                        )),
                )
                .when_some(self.audio_error.clone(), |d, err| {
                    d.child(
                        div()
                            .text_xs()
                            .text_color(t.danger)
                            .child(format!("Audio enumeration error: {err}")),
                    )
                })
                .child(
                    div()
                        .id("mic-device-scroll")
                        .w_full()
                        .max_h(px(220.0))
                        .overflow_y_scroll()
                        .child(device_list),
                )
                .child(
                    div()
                        .flex()
                        .flex_col()
                        .gap(px(6.0))
                        .child(
                            div()
                                .text_xs()
                                .font_weight(gpui::FontWeight::MEDIUM)
                                .text_color(t.text_muted)
                                .child("Device Substring Filter (optional)"),
                        )
                        .child(self.custom_device_input.clone()),
                ),
        );

        let inj_backends = [
            ("Auto", "auto".to_string()),
            ("IBus", "ibus".to_string()),
            ("uinput", "uinput".to_string()),
            ("Portal", "portal".to_string()),
            ("wtype", "wtype".to_string()),
            ("xdotool", "xdotool".to_string()),
            ("Clipboard", "clipboard".to_string()),
        ];

        let injector_card = card(
            t,
            "Text Injection",
            Some("Auto prefers direct IBus typing (no clipboard) with uinput/portal fallback."),
            div()
                .flex()
                .flex_col()
                .gap(px(8.0))
                .child(
                    div()
                        .w_full()
                        .flex()
                        .flex_col()
                        .gap(px(8.0))
                        .py(px(6.0))
                        .child(
                            div()
                                .flex()
                                .flex_col()
                                .gap(px(2.0))
                                .child(
                                    div()
                                        .text_sm()
                                        .font_weight(gpui::FontWeight::MEDIUM)
                                        .text_color(t.text)
                                        .child("Injector Backend"),
                                )
                                .child(
                                    div()
                                        .text_xs()
                                        .text_color(t.text_muted)
                                        .child("How transcribed text is typed into the focused window"),
                                ),
                        )
                        .child(
                            div().flex().items_center().child(segmented(
                                "inj-backend",
                                &inj_backends,
                                &self.draft.injector.backend.to_ascii_lowercase(),
                                t,
                                cx.listener(|this, val: &String, _, cx| {
                                    this.draft.injector.backend = val.clone();
                                    cx.notify();
                                }),
                            )),
                        ),
                )
                .child(setting_row(
                    t,
                    "Fallback Paste Shortcut",
                    "shift+insert works across Kitty/terminals, GTK, Qt, and browsers",
                    segmented(
                        "inj-paste",
                        &[
                            ("Shift+Insert", "shift+insert".to_string()),
                            ("Ctrl+V", "ctrl+v".to_string()),
                            ("Ctrl+Shift+V", "ctrl+shift+v".to_string()),
                        ],
                        &self.draft.injector.paste_shortcut.to_ascii_lowercase(),
                        t,
                        cx.listener(|this, val: &String, _, cx| {
                            this.draft.injector.paste_shortcut = val.clone();
                            cx.notify();
                        }),
                    ),
                ))
                .child(setting_row(
                    t,
                    "Restore Clipboard After Paste",
                    "Preserve your previous clipboard contents when clipboard fallback is used",
                    toggle_switch(
                        "inj-restore",
                        self.draft.injector.restore_clipboard,
                        t,
                        cx.listener(|this, _, _, cx| {
                            this.draft.injector.restore_clipboard =
                                !this.draft.injector.restore_clipboard;
                            cx.notify();
                        }),
                    ),
                ))
                .child(setting_row(
                    t,
                    "Paste Delay",
                    "Wait after setting clipboard before sending paste keystroke",
                    stepper(
                        "inj-paste-delay",
                        self.draft.injector.paste_delay_ms,
                        0,
                        500,
                        10,
                        format!("{} ms", self.draft.injector.paste_delay_ms),
                        t,
                        cx.listener(|this, v, _, cx| {
                            this.draft.injector.paste_delay_ms = *v;
                            cx.notify();
                        }),
                    ),
                ))
                .child(setting_row(
                    t,
                    "Clipboard Restore Delay",
                    "Wait after pasting before restoring previous clipboard contents",
                    stepper(
                        "inj-restore-delay",
                        self.draft.injector.restore_delay_ms,
                        0,
                        2000,
                        50,
                        format!("{} ms", self.draft.injector.restore_delay_ms),
                        t,
                        cx.listener(|this, v, _, cx| {
                            this.draft.injector.restore_delay_ms = *v;
                            cx.notify();
                        }),
                    ),
                )),
        );

        let notify_card = card(
            t,
            "Desktop Notifications",
            Some("Control desktop popups emitted by the background daemon."),
            div()
                .flex()
                .flex_col()
                .gap(px(8.0))
                .child(setting_row(
                    t,
                    "Enable Notifications",
                    "Show error and status alerts via desktop notifications",
                    toggle_switch(
                        "notif-enabled",
                        self.draft.notifications.enabled,
                        t,
                        cx.listener(|this, _, _, cx| {
                            this.draft.notifications.enabled = !this.draft.notifications.enabled;
                            cx.notify();
                        }),
                    ),
                ))
                .child(setting_row(
                    t,
                    "Show Listening Notification",
                    "Display a 'Listening…' popup every time you hold the hotkey",
                    toggle_switch(
                        "notif-listening",
                        self.draft.notifications.show_recording_status,
                        t,
                        cx.listener(|this, _, _, cx| {
                            this.draft.notifications.show_recording_status =
                                !this.draft.notifications.show_recording_status;
                            cx.notify();
                        }),
                    ),
                )),
        );

        div()
            .flex()
            .flex_col()
            .gap(px(16.0))
            .child(audio_card)
            .child(injector_card)
            .child(notify_card)
            .into_any_element()
    }

    fn render_test_lab(&self, cx: &mut Context<Self>) -> AnyElement {
        let t = self.theme();
        let is_recording = matches!(self.mic_test, MicTestState::Recording { .. });
        let is_transcribing = matches!(self.mic_test, MicTestState::Transcribing);

        let mic_body = match &self.mic_test {
            MicTestState::Idle => div()
                .text_xs()
                .text_color(t.text_muted)
                .child("Click Start Recording, speak a sentence in Persian or English, then click Stop & Transcribe.")
                .into_any_element(),
            MicTestState::Recording {
                started_at,
                level_rms,
            } => {
                let secs = started_at.elapsed().as_secs_f32();
                let level = (*level_rms * 8.0).clamp(0.03, 1.0);
                div()
                    .flex()
                    .flex_col()
                    .gap(px(8.0))
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .justify_between()
                            .child(badge(format!("Recording {secs:.1}s"), BadgeTone::Danger, t))
                            .child(
                                div()
                                    .text_xs()
                                    .text_color(t.text_muted)
                                    .child(format!("RMS {:.3}", level_rms)),
                            ),
                    )
                    .child(
                        div()
                            .w_full()
                            .h(px(8.0))
                            .rounded(px(4.0))
                            .bg(t.elevated_bg)
                            .child(
                                div()
                                    .h_full()
                                    .w(gpui::relative(level))
                                    .rounded(px(4.0))
                                    .bg(t.success),
                            ),
                    )
                    .into_any_element()
            }
            MicTestState::Transcribing => div()
                .flex()
                .items_center()
                .gap(px(8.0))
                .child(badge("Transcribing…", BadgeTone::Accent, t))
                .child(
                    div()
                        .text_xs()
                        .text_color(t.text_muted)
                        .child("Running tinyasr on captured 16 kHz audio..."),
                )
                .into_any_element(),
            MicTestState::Done {
                transcript,
                language,
                audio_secs,
                decode_ms,
                rtf,
            } => {
                let tr_copy = transcript.clone();
                div()
                    .flex()
                    .flex_col()
                    .gap(px(10.0))
                    .child(
                        div()
                            .flex()
                            .flex_wrap()
                            .items_center()
                            .gap(px(8.0))
                            .child(badge(format!("Lang: {language}"), BadgeTone::Accent, t))
                            .child(badge(format!("Audio: {audio_secs:.2}s"), BadgeTone::Neutral, t))
                            .child(badge(format!("Decode: {decode_ms}ms"), BadgeTone::Neutral, t))
                            .child(badge(format!("RTF: {rtf:.3}"), BadgeTone::Success, t)),
                    )
                    .child(
                        div()
                            .p(px(12.0))
                            .rounded(px(8.0))
                            .bg(t.input_bg)
                            .border_1()
                            .border_color(t.border)
                            .text_sm()
                            .text_color(t.text)
                            .child(if transcript.is_empty() {
                                "(no speech detected)".to_string()
                            } else {
                                transcript.clone()
                            }),
                    )
                    .child(
                        div().flex().child(btn(
                            "copy-transcript",
                            "Copy Transcript",
                            ButtonVariant::Secondary,
                            transcript.is_empty(),
                            t,
                            cx.listener(move |this, _, _, cx| {
                                cx.write_to_clipboard(ClipboardItem::new_string(tr_copy.clone()));
                                this.toast = Some((
                                    ToastKind::Info,
                                    "Copied transcript to clipboard.".to_string(),
                                ));
                                cx.notify();
                            }),
                        )),
                    )
                    .into_any_element()
            }
            MicTestState::Error(err) => div()
                .flex()
                .items_center()
                .justify_between()
                .gap(px(10.0))
                .child(div().text_xs().text_color(t.danger).child(err.clone()))
                .child(btn(
                    "goto-models",
                    "Go to Speech & Models",
                    ButtonVariant::Secondary,
                    false,
                    t,
                    cx.listener(|this, _, _, cx| {
                        this.active_tab = Tab::Speech;
                        cx.notify();
                    }),
                ))
                .into_any_element(),
        };

        let mic_card = card(
            t,
            "Microphone & ASR Test",
            Some("Test your active microphone, languages, and beam settings before saving."),
            div()
                .flex()
                .flex_col()
                .gap(px(12.0))
                .child(
                    div().flex().items_center().gap(px(10.0)).child(btn(
                        "mic-test-btn",
                        if is_recording {
                            "Stop & Transcribe"
                        } else if is_transcribing {
                            "Transcribing..."
                        } else {
                            "Start Recording"
                        },
                        if is_recording {
                            ButtonVariant::Danger
                        } else {
                            ButtonVariant::Primary
                        },
                        is_transcribing,
                        t,
                        cx.listener(|this, _, _, cx| this.toggle_mic_test(cx)),
                    )),
                )
                .child(mic_body),
        );

        let toml_preview = self
            .draft
            .to_toml_documented()
            .unwrap_or_else(|e| format!("# Error generating TOML: {e}"));
        let toml_copy = toml_preview.clone();

        let preview_card = card(
            t,
            "Live config.toml Preview",
            Some(&self.config_path.display().to_string()),
            div()
                .flex()
                .flex_col()
                .gap(px(10.0))
                .child(
                    div().flex().child(btn(
                        "copy-toml",
                        "Copy TOML",
                        ButtonVariant::Secondary,
                        false,
                        t,
                        cx.listener(move |this, _, _, cx| {
                            cx.write_to_clipboard(ClipboardItem::new_string(toml_copy.clone()));
                            this.toast = Some((
                                ToastKind::Info,
                                "Copied config.toml to clipboard.".to_string(),
                            ));
                            cx.notify();
                        }),
                    )),
                )
                .child(
                    div()
                        .id("toml-scroll")
                        .w_full()
                        .max_h(px(280.0))
                        .p(px(12.0))
                        .rounded(px(8.0))
                        .bg(t.input_bg)
                        .border_1()
                        .border_color(t.border)
                        .overflow_y_scroll()
                        .text_xs()
                        .text_color(t.text_muted)
                        .child(toml_preview),
                ),
        );

        div()
            .flex()
            .flex_col()
            .gap(px(16.0))
            .child(mic_card)
            .child(preview_card)
            .into_any_element()
    }

    fn render_diagnostics(&self, cx: &mut Context<Self>) -> AnyElement {
        let t = self.theme();

        let mut rows = div().flex().flex_col().gap(px(8.0));

        rows = rows.child(self.render_diag_row(
            "Configuration File",
            true,
            format!(
                "{} ({})",
                self.config_path.display(),
                if self.config_path.exists() {
                    "exists"
                } else {
                    "will be created on save"
                }
            ),
        ));

        match &self.diag_model_ok {
            Ok(p) => {
                rows = rows.child(self.render_diag_row(
                    &format!("Model '{}'", self.draft.asr.model),
                    true,
                    format!("ASR={}, VAD={}", p.asr.display(), p.vad.display()),
                ));
            }
            Err(e) => {
                rows = rows.child(self.render_diag_row(
                    &format!("Model '{}'", self.draft.asr.model),
                    false,
                    e.clone(),
                ));
            }
        }

        match &self.diag_audio_ok {
            Ok(info) => {
                rows = rows.child(self.render_diag_row(
                    "Audio Input",
                    true,
                    format!("{} ({} Hz, {} ch)", info.name, info.sample_rate, info.channels),
                ));
            }
            Err(e) => {
                rows = rows.child(self.render_diag_row("Audio Input", false, e.clone()));
            }
        }

        for item in &self.diagnostics {
            rows = rows.child(self.render_diag_row(&item.label, item.ok, item.detail.clone()));
        }

        card(
            t,
            "System Diagnostics (Doctor)",
            Some("Live capability checks for audio, hotkeys, portals, IBus, and text injection."),
            div()
                .flex()
                .flex_col()
                .gap(px(12.0))
                .child(
                    div().flex().child(btn(
                        "diag-rerun",
                        "Run Diagnostics",
                        ButtonVariant::Primary,
                        false,
                        t,
                        cx.listener(|this, _, _, cx| {
                            this.refresh_diagnostics_sync();
                            this.toast =
                                Some((ToastKind::Info, "Diagnostics refreshed.".to_string()));
                            cx.notify();
                        }),
                    )),
                )
                .child(rows),
        )
        .into_any_element()
    }

    fn render_diag_row(&self, label: &str, ok: bool, detail: String) -> AnyElement {
        let t = self.theme();
        div()
            .w_full()
            .min_w(px(0.0))
            .p(px(10.0))
            .rounded(px(8.0))
            .bg(t.input_bg)
            .border_1()
            .border_color(t.border)
            .flex()
            .items_center()
            .justify_between()
            .gap(px(12.0))
            .child(
                div()
                    .flex_1()
                    .min_w(px(0.0))
                    .overflow_hidden()
                    .flex()
                    .flex_col()
                    .gap(px(2.0))
                    .child(
                        div()
                            .text_xs()
                            .font_weight(gpui::FontWeight::SEMIBOLD)
                            .text_color(t.text)
                            .child(label.to_string()),
                    )
                    .child(div().text_xs().text_color(t.text_muted).child(detail)),
            )
            .child(badge(
                if ok { "OK" } else { "Check" },
                if ok {
                    BadgeTone::Success
                } else {
                    BadgeTone::Warning
                },
                t,
            ))
            .into_any_element()
    }

    fn render_bottom_bar(&self, cx: &mut Context<Self>) -> AnyElement {
        let t = self.theme();
        let dirty = self.is_dirty();
        let validation = self.draft.validate();
        let valid = validation.is_ok();

        let status_el = if let Err(err) = &validation {
            div()
                .text_xs()
                .font_weight(gpui::FontWeight::MEDIUM)
                .text_color(t.danger)
                .child(format!("Invalid setting: {err}"))
                .into_any_element()
        } else if dirty {
            div()
                .text_xs()
                .font_weight(gpui::FontWeight::MEDIUM)
                .text_color(t.warning)
                .child("Unsaved changes")
                .into_any_element()
        } else {
            div()
                .text_xs()
                .text_color(t.text_muted)
                .child("All changes saved")
                .into_any_element()
        };

        let can_restart = self.service_status.supported && self.service_status.installed;

        div()
            .w_full()
            .px(px(24.0))
            .py(px(12.0))
            .bg(t.sidebar_bg)
            .border_t_1()
            .border_color(t.border)
            .flex()
            .items_center()
            .justify_between()
            .gap(px(12.0))
            .child(div().flex_1().min_w(px(0.0)).child(status_el))
            .child(
                div()
                    .flex_shrink_0()
                    .flex()
                    .items_center()
                    .gap(px(8.0))
                    .child(btn(
                        "bar-reset",
                        "Reset Defaults",
                        ButtonVariant::Ghost,
                        false,
                        t,
                        cx.listener(|this, _, _, cx| this.reset_defaults(cx)),
                    ))
                    .when(dirty, |d| {
                        d.child(btn(
                            "bar-discard",
                            "Discard",
                            ButtonVariant::Secondary,
                            false,
                            t,
                            cx.listener(|this, _, _, cx| this.discard_changes(cx)),
                        ))
                    })
                    .child(btn(
                        "bar-save",
                        "Save",
                        if can_restart {
                            ButtonVariant::Secondary
                        } else {
                            ButtonVariant::Primary
                        },
                        !valid || !dirty,
                        t,
                        cx.listener(|this, _, _, cx| this.save_config(false, cx)),
                    ))
                    .when(can_restart, |d| {
                        d.child(btn(
                            "bar-save-restart",
                            "Save & Restart Service",
                            ButtonVariant::Primary,
                            !valid || self.service_busy,
                            t,
                            cx.listener(|this, _, _, cx| this.save_config(true, cx)),
                        ))
                    }),
            )
            .into_any_element()
    }
}

impl Focusable for SettingsApp {
    fn focus_handle(&self, _cx: &gpui::App) -> FocusHandle {
        self.focus_handle.clone()
    }
}

impl Render for SettingsApp {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let t = self.theme();
        let client_decorations =
            matches!(window.window_decorations(), gpui::Decorations::Client { .. });

        let page_body = match self.active_tab {
            Tab::Overview => self.render_overview(cx),
            Tab::Hotkey => self.render_hotkey(cx),
            Tab::Speech => self.render_speech(cx),
            Tab::AudioInjector => self.render_audio_injector(cx),
            Tab::TestLab => self.render_test_lab(cx),
            Tab::Diagnostics => self.render_diagnostics(cx),
        };

        let toast_banner = self.toast.as_ref().map(|(kind, msg)| {
            let (bg, fg) = match kind {
                ToastKind::Success => (t.success_bg, t.success),
                ToastKind::Error => (t.danger_bg, t.danger),
                ToastKind::Info => (t.accent_bg, t.accent),
            };
            div()
                .w_full()
                .px(px(24.0))
                .py(px(10.0))
                .bg(bg)
                .border_b_1()
                .border_color(fg)
                .flex()
                .items_center()
                .justify_between()
                .gap(px(12.0))
                .child(
                    div()
                        .flex_1()
                        .min_w(px(0.0))
                        .text_xs()
                        .font_weight(gpui::FontWeight::MEDIUM)
                        .text_color(fg)
                        .child(msg.clone()),
                )
                .child(btn(
                    "toast-dismiss",
                    "Dismiss",
                    ButtonVariant::Ghost,
                    false,
                    t,
                    cx.listener(|this, _, _, cx| {
                        this.toast = None;
                        cx.notify();
                    }),
                ))
        });

        let titlebar = if client_decorations {
            Some(
                div()
                    .w_full()
                    .h(px(38.0))
                    .px(px(14.0))
                    .bg(t.sidebar_bg)
                    .border_b_1()
                    .border_color(t.border)
                    .flex()
                    .items_center()
                    .justify_between()
                    .on_mouse_down(gpui::MouseButton::Left, |_, window, _| {
                        window.start_window_move();
                    })
                    .child(
                        div()
                            .text_xs()
                            .font_weight(gpui::FontWeight::SEMIBOLD)
                            .text_color(t.text_muted)
                            .child("Shenava Dictation — Settings"),
                    )
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap(px(6.0))
                            .child(
                                div()
                                    .id("win-min")
                                    .w(px(26.0))
                                    .h(px(24.0))
                                    .rounded(px(6.0))
                                    .flex()
                                    .items_center()
                                    .justify_center()
                                    .text_xs()
                                    .text_color(t.text_muted)
                                    .cursor_pointer()
                                    .hover(|s| s.bg(t.elevated_bg))
                                    .on_mouse_down(gpui::MouseButton::Left, |_, _, cx| {
                                        cx.stop_propagation();
                                    })
                                    .on_click(|_, window, _| {
                                        window.minimize_window();
                                    })
                                    .child("−"),
                            )
                            .child(
                                div()
                                    .id("win-max")
                                    .w(px(26.0))
                                    .h(px(24.0))
                                    .rounded(px(6.0))
                                    .flex()
                                    .items_center()
                                    .justify_center()
                                    .text_xs()
                                    .text_color(t.text_muted)
                                    .cursor_pointer()
                                    .hover(|s| s.bg(t.elevated_bg))
                                    .on_mouse_down(gpui::MouseButton::Left, |_, _, cx| {
                                        cx.stop_propagation();
                                    })
                                    .on_click(|_, window, _| {
                                        window.zoom_window();
                                    })
                                    .child("□"),
                            )
                            .child(
                                div()
                                    .id("win-close")
                                    .w(px(26.0))
                                    .h(px(24.0))
                                    .rounded(px(6.0))
                                    .flex()
                                    .items_center()
                                    .justify_center()
                                    .text_xs()
                                    .text_color(t.text_muted)
                                    .cursor_pointer()
                                    .hover(|s| s.bg(t.danger_bg).text_color(t.danger))
                                    .on_mouse_down(gpui::MouseButton::Left, |_, _, cx| {
                                        cx.stop_propagation();
                                    })
                                    .on_click(|_, _, cx| {
                                        cx.quit();
                                    })
                                    .child("×"),
                            ),
                    ),
            )
        } else {
            None
        };

        div()
            .track_focus(&self.focus_handle)
            .on_key_down(cx.listener(Self::handle_root_key_down))
            .size_full()
            .bg(t.bg)
            .text_color(t.text)
            .flex()
            .flex_col()
            .when_some(titlebar, |d, tb| d.child(tb))
            .child(
                div()
                    .flex_1()
                    .min_h(px(0.0))
                    .w_full()
                    .flex()
                    .child(self.render_sidebar(cx))
                    .child(
                        div()
                            .flex_1()
                            .min_w(px(0.0))
                            .h_full()
                            .flex()
                            .flex_col()
                            .when_some(toast_banner, |d, b| d.child(b))
                            .child(
                                div()
                                    .id("main-scroll")
                                    .flex_1()
                                    .min_h(px(0.0))
                                    .overflow_y_scroll()
                                    .track_scroll(&self.content_scroll)
                                    .p(px(24.0))
                                    .child(
                                        div()
                                            .w_full()
                                            .max_w(px(840.0))
                                            .flex()
                                            .flex_col()
                                            .gap(px(16.0))
                                            .child(
                                                div()
                                                    .text_xl()
                                                    .font_weight(gpui::FontWeight::BOLD)
                                                    .text_color(t.text)
                                                    .child(self.active_tab.label()),
                                            )
                                            .child(page_body),
                                    ),
                            )
                            .child(self.render_bottom_bar(cx)),
                    ),
            )
    }
}

pub fn gpui_keystroke_to_trigger(ks: &Keystroke) -> Option<KeyTrigger> {
    let mut modifiers = Vec::new();
    if ks.modifiers.control {
        modifiers.push(KeyName::LeftCtrl);
    }
    if ks.modifiers.alt {
        modifiers.push(KeyName::LeftAlt);
    }
    if ks.modifiers.shift {
        modifiers.push(KeyName::LeftShift);
    }
    if ks.modifiers.platform {
        modifiers.push(KeyName::LeftSuper);
    }

    let key_str = ks.key.trim().to_ascii_lowercase();
    let key = match key_str.as_str() {
        "space" | " " => KeyName::Space,
        "enter" | "return" => KeyName::Enter,
        "tab" => KeyName::Tab,
        "escape" | "esc" => KeyName::Escape,
        "insert" => KeyName::Insert,
        "pause" => KeyName::Pause,
        "capslock" | "caps_lock" => KeyName::CapsLock,
        "scrolllock" | "scroll_lock" => KeyName::ScrollLock,
        "f1" => KeyName::F1,
        "f2" => KeyName::F2,
        "f3" => KeyName::F3,
        "f4" => KeyName::F4,
        "f5" => KeyName::F5,
        "f6" => KeyName::F6,
        "f7" => KeyName::F7,
        "f8" => KeyName::F8,
        "f9" => KeyName::F9,
        "f10" => KeyName::F10,
        "f11" => KeyName::F11,
        "f12" => KeyName::F12,
        s if s.len() == 1 => {
            let ch = s.chars().next()?;
            if ch.is_ascii_alphabetic() {
                KeyName::Letter(ch.to_ascii_uppercase())
            } else if ch.is_ascii_digit() {
                KeyName::Digit(ch)
            } else {
                return None;
            }
        }
        _ => return None,
    };

    Some(KeyTrigger { modifiers, key })
}

#[cfg(test)]
mod tests {
    use super::*;
    use gpui::Modifiers;

    #[test]
    fn converts_gpui_keystroke_to_key_trigger() {
        let ks = Keystroke {
            modifiers: Modifiers {
                control: true,
                alt: true,
                shift: false,
                platform: false,
                function: false,
            },
            key: "d".to_string(),
            key_char: None,
        };
        let tr = gpui_keystroke_to_trigger(&ks).unwrap();
        assert_eq!(tr.to_config_string(), "Ctrl+Alt+D");

        let ks_f9 = Keystroke {
            modifiers: Modifiers::default(),
            key: "f9".to_string(),
            key_char: None,
        };
        assert_eq!(gpui_keystroke_to_trigger(&ks_f9).unwrap().to_config_string(), "F9");

        let ks_super_space = Keystroke {
            modifiers: Modifiers {
                platform: true,
                ..Default::default()
            },
            key: "space".to_string(),
            key_char: None,
        };
        assert_eq!(
            gpui_keystroke_to_trigger(&ks_super_space)
                .unwrap()
                .to_config_string(),
            "Super+Space"
        );
    }
}
