//! Whisper model catalog and downloads (GGML files from the whisper.cpp Hugging Face repo).

use std::io::Write;
use std::path::{Path, PathBuf};

use anyhow::{Context, Result, anyhow};
use futures_util::StreamExt;
use serde::Serialize;

#[derive(Debug, Clone, Copy, Serialize)]
pub struct ModelSpec {
    pub id: &'static str,
    pub label: &'static str,
    pub file: &'static str,
    /// Approximate download size in MB.
    pub size_mb: u32,
    pub note: &'static str,
}

pub const CATALOG: &[ModelSpec] = &[
    ModelSpec {
        id: "tiny",
        label: "Tiny",
        file: "ggml-tiny.bin",
        size_mb: 75,
        note: "最速・低精度。動作確認やライブ表示向け",
    },
    ModelSpec {
        id: "base",
        label: "Base",
        file: "ggml-base.bin",
        size_mb: 142,
        note: "軽量。ライブ表示の既定",
    },
    ModelSpec {
        id: "small",
        label: "Small",
        file: "ggml-small.bin",
        size_mb: 466,
        note: "CPU でも実用的な速度と精度のバランス(既定)",
    },
    ModelSpec {
        id: "medium-q5",
        label: "Medium (Q5)",
        file: "ggml-medium-q5_0.bin",
        size_mb: 514,
        note: "高精度。CPU ではやや遅い",
    },
    ModelSpec {
        id: "large-v3-turbo-q5",
        label: "Large v3 Turbo (Q5)",
        file: "ggml-large-v3-turbo-q5_0.bin",
        size_mb: 547,
        note: "最高精度クラス。GPU 推奨",
    },
    ModelSpec {
        id: "large-v3-turbo",
        label: "Large v3 Turbo",
        file: "ggml-large-v3-turbo.bin",
        size_mb: 1624,
        note: "最高精度クラス(非量子化)。GPU 推奨",
    },
];

const BASE_URL: &str = "https://huggingface.co/ggerganov/whisper.cpp/resolve/main/";

pub fn find(id: &str) -> Option<&'static ModelSpec> {
    CATALOG.iter().find(|m| m.id == id)
}

pub fn model_path(models_dir: &Path, spec: &ModelSpec) -> PathBuf {
    models_dir.join(spec.file)
}

pub fn path_for_id(models_dir: &Path, id: &str) -> Result<PathBuf> {
    let spec = find(id).ok_or_else(|| anyhow!("不明なモデルです: {id}"))?;
    Ok(model_path(models_dir, spec))
}

#[derive(Debug, Clone, Serialize)]
pub struct ModelStatus {
    #[serde(flatten)]
    pub spec: ModelSpec,
    pub downloaded: bool,
}

pub fn statuses(models_dir: &Path) -> Vec<ModelStatus> {
    CATALOG
        .iter()
        .map(|spec| ModelStatus {
            spec: *spec,
            downloaded: model_path(models_dir, spec).exists(),
        })
        .collect()
}

/// Downloads a model to `<file>.part` and renames it into place when complete.
/// `progress(downloaded, total)` is called as data arrives; returning `false` cancels.
pub async fn download(
    models_dir: &Path,
    id: &str,
    mut progress: impl FnMut(u64, Option<u64>) -> bool,
) -> Result<PathBuf> {
    let spec = find(id).ok_or_else(|| anyhow!("不明なモデルです: {id}"))?;
    std::fs::create_dir_all(models_dir)?;
    let dest = model_path(models_dir, spec);
    let part = dest.with_extension("bin.part");

    let response = reqwest::get(format!("{BASE_URL}{}", spec.file))
        .await
        .context("ダウンロードを開始できません。ネットワーク接続を確認してください")?
        .error_for_status()
        .context("ダウンロードに失敗しました")?;
    let total = response.content_length();
    let mut file = std::fs::File::create(&part)?;
    let mut downloaded = 0u64;
    let mut stream = response.bytes_stream();
    while let Some(chunk) = stream.next().await {
        let chunk = chunk.context("ダウンロードが中断されました")?;
        file.write_all(&chunk)?;
        downloaded += chunk.len() as u64;
        if !progress(downloaded, total) {
            drop(file);
            let _ = std::fs::remove_file(&part);
            return Err(anyhow!("cancelled"));
        }
    }
    drop(file);
    if let Some(total) = total
        && downloaded != total
    {
        let _ = std::fs::remove_file(&part);
        return Err(anyhow!(
            "ダウンロードが途中で切れました ({downloaded}/{total} bytes)"
        ));
    }
    std::fs::rename(&part, &dest)?;
    Ok(dest)
}

pub fn delete(models_dir: &Path, id: &str) -> Result<()> {
    let path = path_for_id(models_dir, id)?;
    if path.exists() {
        std::fs::remove_file(path)?;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn catalog_ids_are_unique_and_defaults_exist() {
        let mut ids: Vec<_> = CATALOG.iter().map(|m| m.id).collect();
        ids.sort();
        ids.dedup();
        assert_eq!(ids.len(), CATALOG.len());
        let defaults = crate::settings::Settings::default();
        assert!(find(&defaults.model).is_some());
        assert!(find(&defaults.live_model).is_some());
    }

    #[test]
    fn status_reflects_files() {
        let dir = tempfile::tempdir().unwrap();
        assert!(statuses(dir.path()).iter().all(|s| !s.downloaded));
        std::fs::write(dir.path().join("ggml-tiny.bin"), b"x").unwrap();
        let st = statuses(dir.path());
        assert!(st.iter().find(|s| s.spec.id == "tiny").unwrap().downloaded);
    }
}
