//! Song downloads and the on-disk cache for remote cover images.

use crate::{http, library};
use anyhow::{Context, Result};
use std::fs;
use std::io::BufWriter;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};

/// Progress shared between the download thread and the UI.
#[derive(Debug, Default)]
pub struct Progress {
    downloaded: AtomicU64,
    total: AtomicU64,
    installing: AtomicBool,
    cancelled: AtomicBool,
}

impl Progress {
    /// 0..=1, or `None` when the size is unknown.
    pub fn fraction(&self) -> Option<f32> {
        let total = self.total.load(Ordering::Relaxed);
        (total > 0).then(|| (self.downloaded.load(Ordering::Relaxed) as f64 / total as f64).min(1.0) as f32)
    }

    pub fn downloaded(&self) -> u64 {
        self.downloaded.load(Ordering::Relaxed)
    }

    pub fn is_installing(&self) -> bool {
        self.installing.load(Ordering::Relaxed)
    }

    pub fn cancel(&self) {
        self.cancelled.store(true, Ordering::Relaxed);
    }
}

/// Downloads a song archive and installs it into the library (blocking).
pub fn download_song(url: &str, root: &Path, remote_id: &str, progress: &Progress) -> Result<Vec<PathBuf>> {
    let scratch = library::scratch_dir(root, &format!("dl-{}", stable_hash(remote_id)))?;
    let archive = scratch.join("song.zip");
    let result = (|| {
        let mut file = BufWriter::new(fs::File::create(&archive)?);
        http::download(url, &mut file, |done, total| {
            progress.downloaded.store(done, Ordering::Relaxed);
            progress.total.store(total.unwrap_or(0), Ordering::Relaxed);
            !progress.cancelled.load(Ordering::Relaxed)
        })?;
        drop(file);
        progress.installing.store(true, Ordering::Relaxed);
        library::install_zip(&archive, root, Some(remote_id))
    })();
    let _ = fs::remove_dir_all(&scratch);
    result
}

/// Returns the cached copy of `url`, downloading it if needed (blocking).
pub fn cached_file(url: &str, cache_dir: &Path) -> Result<PathBuf> {
    let extension = url
        .rsplit('/')
        .next()
        .and_then(|name| name.split(['?', '#']).next())
        .and_then(|name| name.rsplit_once('.'))
        .map(|(_, ext)| ext.to_ascii_lowercase())
        .filter(|ext| ext.len() <= 4 && ext.chars().all(|c| c.is_ascii_alphanumeric()))
        .unwrap_or_else(|| "img".into());
    let path = cache_dir.join(format!("{:016x}.{extension}", stable_hash(url)));
    if path.is_file() {
        return Ok(path);
    }
    fs::create_dir_all(cache_dir)?;
    let partial = path.with_extension("part");
    let mut file = BufWriter::new(fs::File::create(&partial)?);
    http::download(url, &mut file, |done, _| done < 16 << 20).with_context(|| format!("fetching {url}"))?;
    drop(file);
    fs::rename(&partial, &path)?;
    Ok(path)
}

/// FNV-1a: stable across builds, unlike `DefaultHasher`.
pub fn stable_hash(text: &str) -> u64 {
    text.bytes().fold(0xcbf29ce484222325, |hash, b| (hash ^ b as u64).wrapping_mul(0x100000001b3))
}
