//! Small cached copies of cover images. Covers are often 1000px+ PNGs; the
//! UI only needs thumbnails, which keeps memory use low on phones.

use crate::downloads::stable_hash;
use anyhow::{Context, Result};
use std::path::{Path, PathBuf};

pub const SIZE: u32 = 256;

/// Returns a cached `SIZE`px JPEG thumbnail of `source`, creating it if needed.
pub fn thumbnail(source: &Path, cache_dir: &Path) -> Result<PathBuf> {
    let modified = std::fs::metadata(source)
        .and_then(|m| m.modified())
        .ok()
        .and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok())
        .map_or(0, |d| d.as_secs());
    let key = stable_hash(&format!("{}|{modified}|{SIZE}", source.display()));
    let target = cache_dir.join(format!("{key:016x}.jpg"));
    if target.is_file() {
        return Ok(target);
    }
    std::fs::create_dir_all(cache_dir)?;
    let image = image::ImageReader::open(source)?
        .with_guessed_format()?
        .decode()
        .with_context(|| format!("decoding {}", source.display()))?;
    let thumb = image.resize_to_fill(SIZE, SIZE, image::imageops::FilterType::Triangle).to_rgb8();
    let partial = target.with_extension("part");
    thumb.save_with_format(&partial, image::ImageFormat::Jpeg)?;
    std::fs::rename(&partial, &target)?;
    Ok(target)
}
