use std::sync::Arc;
use std::sync::atomic::AtomicBool;
use std::sync::mpsc::Sender;
use std::time::Duration;

use crate::error::Result;

#[derive(Debug, Clone)]
pub struct Transcript {
    pub text: String,
    pub language: Option<String>,
    pub audio_duration: Duration,
    pub decode_duration: Duration,
}

#[derive(Debug, Clone)]
pub struct AudioDeviceInfo {
    pub name: String,
    pub sample_rate: u32,
    pub channels: u16,
}

pub trait AsrEngine: Send + Sync {
    fn preload(&self) -> Result<()>;
    fn unload_if_idle(&self, idle_for: Duration) -> bool;
    fn is_loaded(&self) -> bool;
    fn transcribe(&self, audio_16k: &[f32], languages: &[String], beam: usize) -> Result<Transcript>;
    fn supported_languages(&self) -> Result<Vec<String>>;
}

pub trait AudioCapture: Send {
    fn start(&mut self) -> Result<()>;
    fn stop(&mut self) -> Result<Vec<f32>>;
    fn device_info(&self) -> Result<AudioDeviceInfo>;
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum HotkeyEvent {
    Pressed,
    Released,
}

pub trait HotkeyListener: Send {
    fn backend_name(&self) -> &'static str;
    fn run(self: Box<Self>, tx: Sender<HotkeyEvent>, shutdown: Arc<AtomicBool>) -> Result<()>;
}

pub trait TextInjector: Send {
    fn backend_name(&self) -> &'static str;
    fn inject_text(&mut self, text: &str) -> Result<()>;
}

pub trait Notifier: Send + Sync {
    fn notify(&self, summary: &str, body: &str);
}

pub struct NullNotifier;

impl Notifier for NullNotifier {
    fn notify(&self, _summary: &str, _body: &str) {}
}
