use std::fs::{self, File};
use std::io::{Read, Write};
use std::path::{Path, PathBuf};

use directories::ProjectDirs;
use sha2::{Digest, Sha256};

use crate::error::{DictateError, Result};

#[derive(Debug, Clone)]
pub struct ModelFileSpec {
    pub filename: &'static str,
    pub url: &'static str,
    pub sha256: &'static str,
    pub size_bytes: u64,
}

#[derive(Debug, Clone)]
pub struct ModelPreset {
    pub name: &'static str,
    pub description: &'static str,
    pub asr: ModelFileSpec,
    pub vad: ModelFileSpec,
}

#[derive(Debug, Clone)]
pub struct ModelPaths {
    pub asr: PathBuf,
    pub vad: PathBuf,
}

const SILERO_VAD_SPEC: ModelFileSpec = ModelFileSpec {
    filename: "silero_vad.onnx",
    url: "https://huggingface.co/Reza2kn/Shenava-Rizeh-v1.5/resolve/main/silero_vad.onnx",
    sha256: "f6f4407b41e05e277e7f5cfd9b9ae957b1dfe763c6076a934734c0b448e09b31",
    size_bytes: 2_204_103,
};

pub const PRESETS: &[ModelPreset] = &[ModelPreset {
    name: "shenava-rizeh-v1.5",
    description: "Shenava Rizeh v1.5 (60M int4, fine-tuned Persian + English, 34 MB)",
    asr: ModelFileSpec {
        filename: "shenava-rizeh-v1.5.tzf",
        url: "https://huggingface.co/Reza2kn/Shenava-Rizeh-v1.5/resolve/main/shenava-rizeh-v1.5.tzf",
        sha256: "e04254685527e8d8a708d0cfd2e0dc18d1a589a002e9beb898057c6904dfd78a",
        size_bytes: 34_619_127,
    },
    vad: SILERO_VAD_SPEC,
}];

pub fn models_dir() -> Result<PathBuf> {
    if let Some(dirs) = ProjectDirs::from("io.github", "shenava-dict", "shenava-dict") {
        return Ok(dirs.data_local_dir().join("models"));
    }
    if let Ok(xdg) = std::env::var("XDG_DATA_HOME")
        && !xdg.is_empty()
    {
        return Ok(PathBuf::from(xdg).join("shenava-dict").join("models"));
    }
    if let Ok(home) = std::env::var("HOME")
        && !home.is_empty()
    {
        return Ok(PathBuf::from(home)
            .join(".local")
            .join("share")
            .join("shenava-dict")
            .join("models"));
    }
    Err(DictateError::Model(
        "could not determine data directory for models".to_string(),
    ))
}

pub fn data_dir() -> Result<PathBuf> {
    models_dir().map(|p| p.parent().unwrap().to_path_buf())
}

pub fn find_preset(name: &str) -> Option<&'static ModelPreset> {
    PRESETS
        .iter()
        .find(|p| p.name.eq_ignore_ascii_case(name.trim()))
}

pub const SYSTEM_MODELS_DIRS: &[&str] = &[
    "/usr/local/share/shenava-dict/models",
    "/usr/share/shenava-dict/models",
];

pub fn resolve_model_paths(spec: &str) -> Result<ModelPaths> {
    let user_dir = models_dir()?;
    let mut search_dirs = vec![user_dir.clone()];
    for sys_dir in SYSTEM_MODELS_DIRS {
        search_dirs.push(PathBuf::from(sys_dir));
    }

    if let Some(preset) = find_preset(spec) {
        for dir in &search_dirs {
            let asr = dir.join(preset.asr.filename);
            let vad = dir.join(preset.vad.filename);
            if asr.exists() && vad.exists() {
                return Ok(ModelPaths { asr, vad });
            }
        }
        return Err(DictateError::Model(format!(
            "model '{}' not found in {} or system dirs — run `shenava-dict setup` or `shenava-dict model download {}`",
            preset.name,
            user_dir.display(),
            preset.name
        )));
    }

    let asr_path = PathBuf::from(spec);
    if !asr_path.exists() {
        return Err(DictateError::Model(format!(
            "model '{spec}' is neither a known preset nor an existing file"
        )));
    }
    let sibling_vad = asr_path
        .parent()
        .map(|p| p.join("silero_vad.onnx"))
        .filter(|p| p.exists());
    let vad = sibling_vad
        .or_else(|| {
            search_dirs
                .iter()
                .map(|d| d.join("silero_vad.onnx"))
                .find(|p| p.exists())
        })
        .unwrap_or_else(|| user_dir.join("silero_vad.onnx"));
    if !vad.exists() {
        return Err(DictateError::Model(format!(
            "silero_vad.onnx not found alongside {} or in {}",
            asr_path.display(),
            user_dir.display()
        )));
    }
    Ok(ModelPaths { asr: asr_path, vad })
}

pub fn download_preset<F>(name: &str, on_progress: F) -> Result<ModelPaths>
where
    F: FnMut(&str, u64, u64),
{
    let dir = models_dir()?;
    download_preset_to(name, &dir, on_progress)
}

pub fn download_preset_to<F>(name: &str, dir: &Path, mut on_progress: F) -> Result<ModelPaths>
where
    F: FnMut(&str, u64, u64),
{
    let preset = find_preset(name)
        .ok_or_else(|| DictateError::Model(format!("unknown model preset '{name}'")))?;
    fs::create_dir_all(dir)?;

    let asr_path = dir.join(preset.asr.filename);
    let vad_path = dir.join(preset.vad.filename);

    ensure_file(&preset.asr, &asr_path, &mut on_progress)?;
    ensure_file(&preset.vad, &vad_path, &mut on_progress)?;

    Ok(ModelPaths {
        asr: asr_path,
        vad: vad_path,
    })
}

fn ensure_file<F>(spec: &ModelFileSpec, dest: &Path, on_progress: &mut F) -> Result<()>
where
    F: FnMut(&str, u64, u64),
{
    if dest.exists() {
        if verify_sha256(dest, spec.sha256).is_ok() {
            return Ok(());
        }
        tracing::warn!(
            "existing {} failed checksum verification, re-downloading",
            dest.display()
        );
    }

    let tmp = dest.with_extension("part");
    let resp = ureq::get(spec.url)
        .call()
        .map_err(|e| DictateError::Http(format!("GET {} failed: {e}", spec.url)))?;

    let total = resp
        .headers()
        .get("content-length")
        .and_then(|v| v.to_str().ok())
        .and_then(|s| s.parse::<u64>().ok())
        .unwrap_or(spec.size_bytes);

    let mut reader = resp.into_body().into_reader();
    let mut out = File::create(&tmp)?;
    let mut hasher = Sha256::new();
    let mut buf = [0u8; 64 * 1024];
    let mut downloaded = 0u64;

    loop {
        let n = reader.read(&mut buf)?;
        if n == 0 {
            break;
        }
        out.write_all(&buf[..n])?;
        hasher.update(&buf[..n]);
        downloaded += n as u64;
        on_progress(spec.filename, downloaded, total);
    }
    out.flush()?;
    drop(out);

    let actual = hex::encode(hasher.finalize());
    if actual != spec.sha256 {
        let _ = fs::remove_file(&tmp);
        return Err(DictateError::Checksum {
            file: spec.filename.to_string(),
            expected: spec.sha256.to_string(),
            actual,
        });
    }

    fs::rename(&tmp, dest)?;
    Ok(())
}

pub fn verify_sha256(path: &Path, expected: &str) -> Result<()> {
    let mut f = File::open(path)?;
    let mut hasher = Sha256::new();
    let mut buf = [0u8; 64 * 1024];
    loop {
        let n = f.read(&mut buf)?;
        if n == 0 {
            break;
        }
        hasher.update(&buf[..n]);
    }
    let actual = hex::encode(hasher.finalize());
    if actual != expected {
        return Err(DictateError::Checksum {
            file: path.display().to_string(),
            expected: expected.to_string(),
            actual,
        });
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    // An unparsable URL makes any download attempt fail without using the network.
    const ABC_SPEC: ModelFileSpec = ModelFileSpec {
        filename: "abc.bin",
        url: "not a url",
        sha256: "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad",
        size_bytes: 3,
    };

    fn temp_file(tag: &str, body: &[u8]) -> PathBuf {
        let path =
            std::env::temp_dir().join(format!("shenava_ensure_{tag}_{}.bin", std::process::id()));
        fs::write(&path, body).unwrap();
        path
    }

    #[test]
    fn verified_file_is_not_downloaded_again() {
        let dest = temp_file("ok", b"abc");
        let mut calls = 0;
        let res = ensure_file(&ABC_SPEC, &dest, &mut |_: &str, _: u64, _: u64| calls += 1);
        let _ = fs::remove_file(&dest);
        res.unwrap();
        assert_eq!(calls, 0);
    }

    #[test]
    fn corrupt_file_triggers_a_download_and_survives_its_failure() {
        let dest = temp_file("bad", b"abd");
        let res = ensure_file(&ABC_SPEC, &dest, &mut |_: &str, _: u64, _: u64| {});
        let kept = fs::read(&dest).unwrap();
        let _ = fs::remove_file(&dest);
        assert!(matches!(res, Err(DictateError::Http(_))));
        assert_eq!(kept, b"abd");
    }
}
