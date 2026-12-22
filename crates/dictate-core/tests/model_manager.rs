//! Path resolution and checksum verification. Nothing here touches the network
//! or writes outside a temporary directory.

use std::fs;
use std::path::PathBuf;
use std::sync::atomic::{AtomicUsize, Ordering};

use dictate_core::DictateError;
use dictate_core::model_manager::{
    PRESETS, SYSTEM_MODELS_DIRS, data_dir, download_preset_to, find_preset, models_dir,
    resolve_model_paths, verify_sha256,
};

struct TempDir(PathBuf);

impl TempDir {
    fn new() -> Self {
        static NEXT: AtomicUsize = AtomicUsize::new(0);
        let dir = std::env::temp_dir().join(format!(
            "shenava_core_model_{}_{}",
            std::process::id(),
            NEXT.fetch_add(1, Ordering::Relaxed)
        ));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        Self(dir)
    }
}

impl Drop for TempDir {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

#[test]
fn models_dir_sits_inside_the_data_dir() {
    let models = models_dir().unwrap();
    assert_eq!(models.file_name().unwrap(), "models");
    assert!(models.to_string_lossy().contains("shenava-dict"));
    assert_eq!(data_dir().unwrap(), models.parent().unwrap());
}

#[test]
fn preset_lookup_ignores_case_and_padding() {
    for preset in PRESETS {
        let shouted = format!("  {} ", preset.name.to_uppercase());
        assert_eq!(find_preset(&shouted).unwrap().name, preset.name);
    }
    assert!(find_preset("").is_none());
    assert!(find_preset("shenava").is_none());
}

#[test]
fn preset_specs_are_well_formed() {
    for preset in PRESETS {
        for file in [&preset.asr, &preset.vad] {
            assert_eq!(file.sha256.len(), 64, "{}", file.filename);
            assert!(
                file.sha256
                    .chars()
                    .all(|c| matches!(c, '0'..='9' | 'a'..='f')),
                "{}",
                file.filename
            );
            assert!(file.url.starts_with("https://"), "{}", file.url);
            assert!(file.url.ends_with(file.filename), "{}", file.url);
            assert!(!file.filename.contains(['/', '\\']), "{}", file.filename);
            assert!(file.size_bytes > 0);
        }
    }
}

#[test]
fn explicit_model_path_uses_the_sibling_vad() {
    let tmp = TempDir::new();
    let asr = tmp.0.join("custom.tzf");
    let vad = tmp.0.join("silero_vad.onnx");
    fs::write(&asr, b"asr").unwrap();
    fs::write(&vad, b"vad").unwrap();

    let paths = resolve_model_paths(asr.to_str().unwrap()).unwrap();
    assert_eq!(paths.asr, asr);
    assert_eq!(paths.vad, vad);
}

#[test]
fn explicit_model_path_without_sibling_vad_falls_back_to_shared_dirs() {
    let tmp = TempDir::new();
    let asr = tmp.0.join("custom.tzf");
    fs::write(&asr, b"asr").unwrap();

    // The outcome depends on what is installed on the machine, so derive it.
    let installed = std::iter::once(models_dir().unwrap())
        .chain(SYSTEM_MODELS_DIRS.iter().map(PathBuf::from))
        .map(|dir| dir.join("silero_vad.onnx"))
        .find(|p| p.exists());

    let result = resolve_model_paths(asr.to_str().unwrap());
    match installed {
        Some(vad) => assert_eq!(result.unwrap().vad, vad),
        None => {
            let err = result.unwrap_err();
            assert!(err.to_string().contains("silero_vad.onnx"), "{err}");
        }
    }
}

#[test]
fn unknown_model_spec_is_an_error() {
    let tmp = TempDir::new();
    let missing = tmp.0.join("nope.tzf");
    let err = resolve_model_paths(missing.to_str().unwrap()).unwrap_err();
    assert!(matches!(err, DictateError::Model(_)));
    assert!(err.to_string().contains("neither a known preset"), "{err}");
}

#[test]
fn downloading_an_unknown_preset_fails_before_creating_anything() {
    let tmp = TempDir::new();
    let target = tmp.0.join("models");
    let err = download_preset_to("no-such-model", &target, |_, _, _| {}).unwrap_err();
    assert!(matches!(err, DictateError::Model(_)), "{err}");
    assert!(!target.exists());
}

#[test]
fn verify_sha256_matches_published_vectors() {
    let tmp = TempDir::new();
    let path = tmp.0.join("data");
    for (body, digest) in [
        (
            Vec::new(),
            "e3b0c44298fc1c149afbf4c8996fb92427ae41e4649b934ca495991b7852b855",
        ),
        (
            b"abc".to_vec(),
            "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad",
        ),
        // Larger than the 64 KiB read buffer.
        (
            vec![b'a'; 1_000_000],
            "cdc76e5c9914fb9281a1c7e284d73e67f1809a48a497200e046d39ccc7112cd0",
        ),
    ] {
        fs::write(&path, &body).unwrap();
        verify_sha256(&path, digest).unwrap();
    }
}

#[test]
fn verify_sha256_reports_mismatch_and_missing_file() {
    let tmp = TempDir::new();
    let path = tmp.0.join("data");
    fs::write(&path, b"abc").unwrap();
    let wrong = "0".repeat(64);

    match verify_sha256(&path, &wrong).unwrap_err() {
        DictateError::Checksum {
            file,
            expected,
            actual,
        } => {
            assert_eq!(file, path.display().to_string());
            assert_eq!(expected, wrong);
            assert!(actual.starts_with("ba7816bf"));
        }
        other => panic!("unexpected error: {other}"),
    }

    let err = verify_sha256(&tmp.0.join("absent"), &wrong).unwrap_err();
    assert!(matches!(err, DictateError::Io(_)), "{err}");
}
