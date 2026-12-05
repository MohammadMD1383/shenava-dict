use std::fs::{self, File};
use std::io::Read;
use std::path::{Path, PathBuf};
use std::sync::Mutex;
use std::time::{Duration, Instant};

use flate2::read::GzDecoder;

use crate::config::AsrMode;
use crate::error::{DictateError, Result};
use crate::traits::{AsrEngine, Transcript};

struct ModelSlot {
    models: Option<tinyasr::Models>,
    last_used: Instant,
}

pub struct TinyAsrEngine {
    asr_path: PathBuf,
    vad_path: PathBuf,
    threads: usize,
    mode: AsrMode,
    slot: Mutex<ModelSlot>,
}

impl TinyAsrEngine {
    pub fn new(asr_path: PathBuf, vad_path: PathBuf, threads: usize, mode: AsrMode) -> Self {
        Self {
            asr_path,
            vad_path,
            threads,
            mode,
            slot: Mutex::new(ModelSlot {
                models: None,
                last_used: Instant::now(),
            }),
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

    fn load_models_from_disk(&self) -> Result<tinyasr::Models> {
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
        Ok(models)
    }

    fn ensure_loaded<'a>(&self, guard: &'a mut ModelSlot) -> Result<&'a tinyasr::Models> {
        if guard.models.is_none() {
            guard.models = Some(self.load_models_from_disk()?);
        }
        guard.last_used = Instant::now();
        Ok(guard.models.as_ref().unwrap())
    }
}

impl AsrEngine for TinyAsrEngine {
    fn preload(&self) -> Result<()> {
        let mut guard = self
            .slot
            .lock()
            .map_err(|_| DictateError::Model("ASR mutex poisoned".to_string()))?;
        let _ = self.ensure_loaded(&mut guard)?;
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
        let mut guard = self
            .slot
            .lock()
            .map_err(|_| DictateError::Model("ASR mutex poisoned".to_string()))?;
        let models = self.ensure_loaded(&mut guard)?;
        Ok(models.langs().into_iter().map(str::to_string).collect())
    }

    fn transcribe(&self, audio_16k: &[f32], languages: &[String], beam: usize) -> Result<Transcript> {
        let audio_duration = Duration::from_secs_f64(audio_16k.len() as f64 / tinyasr::SAMPLE_RATE as f64);
        if audio_16k.is_empty() {
            return Ok(Transcript {
                text: String::new(),
                language: None,
                audio_duration,
                decode_duration: Duration::ZERO,
            });
        }

        let mut guard = self
            .slot
            .lock()
            .map_err(|_| DictateError::Model("ASR mutex poisoned".to_string()))?;
        let models = self.ensure_loaded(&mut guard)?;

        let lang_refs: Vec<&str> = languages.iter().map(String::as_str).collect();
        let t0 = Instant::now();

        let (text, language) = match self.mode {
            AsrMode::Full => {
                let mut tr = tinyasr::Transcription::new(models, audio_16k, &lang_refs, beam.max(1));
                let mut all_words = Vec::new();
                for words in &mut tr {
                    all_words.extend(words);
                }
                let lang = (!all_words.is_empty()).then(|| tr.lang().to_string());
                (format_words(&all_words), lang)
            }
            AsrMode::Streaming => {
                let mut opts = tinyasr::Options::default();
                opts.beam = beam.max(1);
                let mut session = tinyasr::Session::new(models, &lang_refs, opts);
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
        guard.last_used = Instant::now();

        Ok(Transcript {
            text,
            language,
            audio_duration,
            decode_duration,
        })
    }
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
