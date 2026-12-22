pub mod asr;
pub mod config;
pub mod controller;
pub mod error;
pub mod model_manager;
mod shenava_release;
pub mod traits;

pub use asr::TinyAsrEngine;
pub use config::{AsrMode, Config, InjectorConfig, KeyName, KeyTrigger, PasteShortcut};
pub use controller::DictationController;
pub use error::{DictateError, Result};
pub use model_manager::{ModelPaths, ModelPreset};
pub use traits::{
    AsrEngine, AsrSession, AudioCapture, AudioDeviceInfo, HotkeyEvent, HotkeyListener, Notifier,
    StreamUpdate, TextInjector, Transcript,
};
