use std::fs::{self, File};
use std::io::Read;
use std::path::{Path, PathBuf};
use std::sync::mpsc::{self, Sender};
use std::sync::{Arc, Mutex};
use std::thread::JoinHandle;
use std::time::{Duration, Instant};

use flate2::read::GzDecoder;

use crate::config::AsrMode;
use crate::error::{DictateError, Result};
use crate::traits::{AsrEngine, AsrSession, StreamUpdate, Transcript};

struct ModelSlot {
    models: Option<Arc<tinyasr::Models>>,
    last_used: Instant,
}

pub struct TinyAsrEngine {
    asr_path: PathBuf,
    vad_path: PathBuf,
    threads: usize,
    mode: AsrMode,
    slot: Arc<Mutex<ModelSlot>>,
}

impl TinyAsrEngine {
    pub fn new(asr_path: PathBuf, vad_path: PathBuf, threads: usize, mode: AsrMode) -> Self {
        Self {
            asr_path,
            vad_path,
            threads,
            mode,
            slot: Arc::new(Mutex::new(ModelSlot {
                models: None,
                last_used: Instant::now(),
            })),
        }
    }

    fn effective_threads(&self) -> usize {
        if self.threads > 0 {
            return self.threads;
        }
        std::thread::available_parallelism()
            .map(|n| n.get().clamp(1, 2))
            .unwrap_or(2)
    }

    fn load_models_from_disk(&self) -> Result<Arc<tinyasr::Models>> {
        let t0 = Instant::now();
        let asr_bytes = read_maybe_gz(&self.asr_path)?;
        let vad_bytes = fs::read(&self.vad_path)?;

        let mut models = tinyasr::Models::load(tinyasr::Files {
            asr: &asr_bytes,
            vad: &vad_bytes,
        })
        .map_err(|e| DictateError::Model(format!("tinyasr failed to load model: {e}")))?;

        let threads = self.effective_threads();
        models.set_threads(threads);

        tracing::info!(
            load_ms = t0.elapsed().as_millis() as u64,
            threads,
            langs = ?models.langs(),
            "loaded tinyasr model"
        );
        Ok(Arc::new(models))
    }

    fn get_or_load(&self) -> Result<Arc<tinyasr::Models>> {
        let mut guard = self
            .slot
            .lock()
            .map_err(|_| DictateError::Model("ASR mutex poisoned".to_string()))?;
        if guard.models.is_none() {
            guard.models = Some(self.load_models_from_disk()?);
        }
        guard.last_used = Instant::now();
        Ok(Arc::clone(guard.models.as_ref().unwrap()))
    }

    fn touch_last_used(&self) {
        if let Ok(mut guard) = self.slot.lock() {
            guard.last_used = Instant::now();
        }
    }
}

impl AsrEngine for TinyAsrEngine {
    fn preload(&self) -> Result<()> {
        let _ = self.get_or_load()?;
        Ok(())
    }

    fn unload_if_idle(&self, idle_for: Duration) -> bool {
        let Ok(mut guard) = self.slot.lock() else {
            return false;
        };
        if guard.models.is_some() && guard.last_used.elapsed() >= idle_for {
            guard.models = None;
            tracing::info!("unloaded tinyasr model after idle timeout");
            return true;
        }
        false
    }

    fn is_loaded(&self) -> bool {
        self.slot
            .lock()
            .map(|g| g.models.is_some())
            .unwrap_or(false)
    }

    fn supported_languages(&self) -> Result<Vec<String>> {
        let models = self.get_or_load()?;
        Ok(models.langs().into_iter().map(str::to_string).collect())
    }

    fn transcribe(
        &self,
        audio_16k: &[f32],
        languages: &[String],
        beam: usize,
    ) -> Result<Transcript> {
        let audio_duration =
            Duration::from_secs_f64(audio_16k.len() as f64 / tinyasr::SAMPLE_RATE as f64);
        if audio_16k.is_empty() {
            return Ok(Transcript {
                text: String::new(),
                language: None,
                audio_duration,
                decode_duration: Duration::ZERO,
            });
        }

        let models = self.get_or_load()?;
        let lang_refs: Vec<&str> = languages.iter().map(String::as_str).collect();
        let t0 = Instant::now();

        let (text, language) = match self.mode {
            AsrMode::Full => {
                let mut tr =
                    tinyasr::Transcription::new(&models, audio_16k, &lang_refs, beam.max(1));
                let mut all_words = Vec::new();
                for words in &mut tr {
                    all_words.extend(words);
                }
                let lang = (!all_words.is_empty()).then(|| tr.lang().to_string());
                (format_words(&all_words), lang)
            }
            AsrMode::Streaming => {
                let mut opts = tinyasr::Options {
                    beam: beam.max(1),
                    ..Default::default()
                };
                if let Some(first) = languages.first() {
                    opts.start_lang = first.clone();
                }
                let mut session = tinyasr::Session::new(&models, &lang_refs, opts);
                let mut committed: Vec<tinyasr::Word> = Vec::new();
                for chunk in audio_16k.chunks(3200) {
                    apply_session_events(session.push(chunk), &mut committed);
                }
                apply_session_events(session.finish(), &mut committed);
                let lang = (!committed.is_empty()).then(|| session.lang().to_string());
                (format_words(&committed), lang)
            }
        };

        let decode_duration = t0.elapsed();
        self.touch_last_used();

        Ok(Transcript {
            text,
            language,
            audio_duration,
            decode_duration,
        })
    }

    fn start_session(&self, languages: &[String], beam: usize) -> Result<Box<dyn AsrSession>> {
        let models = self.get_or_load()?;
        let languages = languages.to_vec();
        let last_lang = languages.first().cloned().unwrap_or_default();
        let slot = Arc::clone(&self.slot);
        let (tx, rx) = mpsc::channel::<SessionCmd>();

        let worker = std::thread::Builder::new()
            .name("shenava-asr-session".to_string())
            .spawn(move || {
                let lang_refs: Vec<&str> = languages.iter().map(String::as_str).collect();
                let mut opts = tinyasr::Options {
                    beam: beam.max(1),
                    ..Default::default()
                };
                if let Some(first) = languages.first() {
                    opts.start_lang = first.clone();
                }
                let mut session = tinyasr::Session::new(&models, &lang_refs, opts);

                while let Ok(cmd) = rx.recv() {
                    match cmd {
                        SessionCmd::Push(samples, reply) => {
                            let events = session.push(&samples);
                            if let Ok(mut g) = slot.lock() {
                                g.last_used = Instant::now();
                            }
                            let _ = reply.send((map_events(events), session.lang().to_string()));
                        }
                        SessionCmd::Finish(reply) => {
                            let events = session.finish();
                            if let Ok(mut g) = slot.lock() {
                                g.last_used = Instant::now();
                            }
                            let _ = reply.send((map_events(events), session.lang().to_string()));
                            break;
                        }
                    }
                }
            })
            .map_err(|e| DictateError::Model(format!("failed to spawn ASR session thread: {e}")))?;

        Ok(Box::new(TinyAsrSession {
            tx,
            worker: Some(worker),
            last_lang,
        }))
    }
}

enum SessionCmd {
    Push(Vec<f32>, Sender<(Vec<StreamUpdate>, String)>),
    Finish(Sender<(Vec<StreamUpdate>, String)>),
}

struct TinyAsrSession {
    tx: Sender<SessionCmd>,
    worker: Option<JoinHandle<()>>,
    last_lang: String,
}

impl Drop for TinyAsrSession {
    fn drop(&mut self) {
        if let Some(handle) = self.worker.take() {
            let (reply_tx, _reply_rx) = mpsc::channel();
            let _ = self.tx.send(SessionCmd::Finish(reply_tx));
            let _ = handle.join();
        }
    }
}

impl AsrSession for TinyAsrSession {
    fn push(&mut self, audio_16k: &[f32]) -> Result<Vec<StreamUpdate>> {
        if audio_16k.is_empty() {
            return Ok(Vec::new());
        }
        let (reply_tx, reply_rx) = mpsc::channel();
        self.tx
            .send(SessionCmd::Push(audio_16k.to_vec(), reply_tx))
            .map_err(|_| DictateError::Model("ASR session worker exited".to_string()))?;
        let (updates, lang) = reply_rx
            .recv()
            .map_err(|_| DictateError::Model("ASR session worker dropped reply".to_string()))?;
        self.last_lang = lang;
        Ok(updates)
    }

    fn finish(&mut self) -> Result<Vec<StreamUpdate>> {
        let (reply_tx, reply_rx) = mpsc::channel();
        if self.tx.send(SessionCmd::Finish(reply_tx)).is_err() {
            return Ok(Vec::new());
        }
        let (updates, lang) = reply_rx
            .recv()
            .map_err(|_| DictateError::Model("ASR session worker dropped reply".to_string()))?;
        self.last_lang = lang;
        if let Some(handle) = self.worker.take() {
            let _ = handle.join();
        }
        Ok(updates)
    }

    fn language(&self) -> String {
        self.last_lang.clone()
    }
}

fn map_events(events: Vec<tinyasr::Event>) -> Vec<StreamUpdate> {
    let mut out = Vec::new();
    for ev in events {
        match ev {
            tinyasr::Event::Partial { open, tail } => {
                let mut combined = open;
                combined.extend(tail);
                out.push(StreamUpdate::Partial(format_words(&combined)));
            }
            tinyasr::Event::Commit(words) => {
                let text = format_words(&words);
                if !text.is_empty() {
                    out.push(StreamUpdate::Commit(text));
                }
            }
            tinyasr::Event::Replace(words) => {
                let text = format_words(&words);
                if !text.is_empty() {
                    out.push(StreamUpdate::Replace(text));
                }
            }
            tinyasr::Event::Language(lang) => {
                out.push(StreamUpdate::Language(lang));
            }
            tinyasr::Event::Eou { .. } => {}
        }
    }
    out
}

fn apply_session_events(events: Vec<tinyasr::Event>, committed: &mut Vec<tinyasr::Word>) {
    for ev in events {
        match ev {
            tinyasr::Event::Commit(words) => committed.extend(words),
            tinyasr::Event::Replace(words) => *committed = words,
            _ => {}
        }
    }
}

pub fn format_words(words: &[tinyasr::Word]) -> String {
    let mut out = String::new();
    for w in words {
        if w.text.is_empty() {
            continue;
        }
        if !out.is_empty() && !out.ends_with(char::is_whitespace) && !w.join {
            out.push(' ');
        }
        out.push_str(&w.text);
    }
    out.trim().to_string()
}

fn read_maybe_gz(path: &Path) -> Result<Vec<u8>> {
    let is_gz = path
        .extension()
        .and_then(|e| e.to_str())
        .is_some_and(|e| e.eq_ignore_ascii_case("gz"));
    if !is_gz {
        return Ok(fs::read(path)?);
    }
    let f = File::open(path)?;
    let mut decoder = GzDecoder::new(f);
    let mut buf = Vec::new();
    decoder.read_to_end(&mut buf)?;
    Ok(buf)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn formats_words_respecting_join_flag() {
        let words = vec![
            tinyasr::Word {
                text: "سلام".into(),
                start: 0.0,
                end: 0.4,
                join: false,
            },
            tinyasr::Word {
                text: "،".into(),
                start: 0.4,
                end: 0.5,
                join: true,
            },
            tinyasr::Word {
                text: "دنیا".into(),
                start: 0.5,
                end: 0.9,
                join: false,
            },
        ];
        assert_eq!(format_words(&words), "سلام، دنیا");
    }
}
