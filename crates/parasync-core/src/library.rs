//! Local song library: one folder per song containing `.rlrr` charts,
//! audio tracks and a cover image.

use crate::song::RlrrHeader;
use anyhow::{bail, Context, Result};
use serde::{Deserialize, Serialize};
use std::fs;
use std::io;
use std::path::{Path, PathBuf};

/// Written next to downloaded songs to remember where they came from.
pub const MANIFEST: &str = "parasync.json";
const TMP_PREFIX: &str = ".tmp";

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct Manifest {
    /// Identifier of the song in the remote repository.
    pub id: String,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Difficulty {
    pub name: String,
    pub chart: PathBuf,
}

#[derive(Debug, Clone, PartialEq)]
pub struct LocalSong {
    /// Folder name, unique inside the library.
    pub key: String,
    pub dir: PathBuf,
    pub remote_id: Option<String>,
    pub title: String,
    pub artist: String,
    pub creator: String,
    pub cover: Option<PathBuf>,
    /// Small copy of the cover for lists.
    pub thumbnail: Option<PathBuf>,
    pub length: f64,
    pub complexity: f64,
    /// Sorted from easiest to hardest.
    pub difficulties: Vec<Difficulty>,
}

impl LocalSong {
    pub fn matches(&self, query: &str) -> bool {
        let query = query.trim().to_lowercase();
        query.is_empty()
            || self.title.to_lowercase().contains(&query)
            || self.artist.to_lowercase().contains(&query)
            || self.creator.to_lowercase().contains(&query)
    }
}

/// Canonical rank of a difficulty name.
pub fn difficulty_rank(name: &str) -> usize {
    match name.to_ascii_lowercase().as_str() {
        "easy" => 0,
        "medium" | "normal" => 1,
        "hard" => 2,
        "expert" => 3,
        _ => 4,
    }
}

/// Loads every song of `root` in parallel. When `thumbnails` is given,
/// cover thumbnails are generated there.
pub fn scan(root: &Path, thumbnails: Option<&Path>) -> Result<Vec<LocalSong>> {
    fs::create_dir_all(root).with_context(|| format!("creating {}", root.display()))?;
    let dirs: Vec<PathBuf> = fs::read_dir(root)?
        .filter_map(|e| e.ok())
        .filter(|e| e.file_type().map(|t| t.is_dir()).unwrap_or(false))
        .filter(|e| !e.file_name().to_string_lossy().starts_with('.'))
        .map(|e| e.path())
        .collect();

    let workers = std::thread::available_parallelism().map_or(4, |n| n.get()).min(8);
    let chunk = dirs.len().div_ceil(workers).max(1);
    let mut songs: Vec<LocalSong> = std::thread::scope(|scope| {
        dirs.chunks(chunk)
            .map(|part| {
                scope.spawn(move || {
                    part.iter()
                        .filter_map(|d| load_song(d).ok().flatten())
                        .map(|mut song| {
                            if let (Some(cover), Some(dir)) = (&song.cover, thumbnails) {
                                song.thumbnail = crate::thumbnails::thumbnail(cover, dir).ok();
                            }
                            song
                        })
                        .collect::<Vec<_>>()
                })
            })
            .collect::<Vec<_>>()
            .into_iter()
            .flat_map(|h| h.join().unwrap_or_default())
            .collect()
    });
    songs.sort_by(|a, b| {
        a.title
            .to_lowercase()
            .cmp(&b.title.to_lowercase())
            .then_with(|| a.key.cmp(&b.key))
    });
    Ok(songs)
}

/// Loads a single song folder. Returns `None` when it has no charts.
pub fn load_song(dir: &Path) -> Result<Option<LocalSong>> {
    let mut charts: Vec<PathBuf> = fs::read_dir(dir)?
        .filter_map(|e| e.ok())
        .map(|e| e.path())
        .filter(|p| p.extension().is_some_and(|e| e.eq_ignore_ascii_case("rlrr")))
        .collect();
    if charts.is_empty() {
        return Ok(None);
    }
    charts.sort();

    let mut difficulties: Vec<Difficulty> = charts
        .iter()
        .map(|chart| {
            let stem = chart.file_stem().unwrap_or_default().to_string_lossy();
            let name = stem.rsplit_once('_').map_or("Easy", |(_, d)| d).to_string();
            Difficulty { name, chart: chart.clone() }
        })
        .collect();
    difficulties.sort_by_key(|d| (difficulty_rank(&d.name), d.name.clone()));

    let header = charts
        .iter()
        .find_map(|c| RlrrHeader::load(c).ok())
        .context("no readable chart")?;
    let meta = header.recording_metadata;
    let key = dir.file_name().unwrap_or_default().to_string_lossy().into_owned();
    let cover = Some(dir.join(&meta.cover_image_path)).filter(|p| !meta.cover_image_path.is_empty() && p.is_file());
    let remote_id = fs::read(dir.join(MANIFEST))
        .ok()
        .and_then(|b| serde_json::from_slice::<Manifest>(&b).ok())
        .map(|m| m.id);

    Ok(Some(LocalSong {
        title: if meta.title.trim().is_empty() { key.clone() } else { meta.title.trim().to_string() },
        artist: meta.artist.trim().to_string(),
        creator: meta.creator.trim().to_string(),
        key,
        dir: dir.to_path_buf(),
        remote_id,
        cover,
        thumbnail: None,
        length: meta.length,
        complexity: meta.complexity,
        difficulties,
    }))
}

pub fn delete(song: &LocalSong) -> Result<()> {
    fs::remove_dir_all(&song.dir).with_context(|| format!("deleting {}", song.dir.display()))
}

/// Creates a hidden scratch folder inside the library (same filesystem, so
/// moving out of it is a cheap rename).
pub fn scratch_dir(root: &Path, name: &str) -> Result<PathBuf> {
    let dir = root.join(format!("{TMP_PREFIX}-{name}-{}", std::process::id()));
    if dir.exists() {
        fs::remove_dir_all(&dir)?;
    }
    fs::create_dir_all(&dir)?;
    Ok(dir)
}

/// Removes scratch folders left behind by interrupted operations.
pub fn clean_scratch(root: &Path) {
    if let Ok(entries) = fs::read_dir(root) {
        for entry in entries.flatten() {
            if entry.file_name().to_string_lossy().starts_with(TMP_PREFIX) {
                let _ = fs::remove_dir_all(entry.path());
            }
        }
    }
}

/// Installs every song contained in a zip archive. Returns the installed
/// folders. `remote_id` is recorded in the manifest of each song.
pub fn install_zip(zip_path: &Path, root: &Path, remote_id: Option<&str>) -> Result<Vec<PathBuf>> {
    let fallback_name = zip_path
        .file_stem()
        .map(|s| s.to_string_lossy().into_owned())
        .unwrap_or_else(|| "song".into());
    let scratch = scratch_dir(root, "extract")?;
    let result = (|| {
        let file = fs::File::open(zip_path).with_context(|| format!("opening {}", zip_path.display()))?;
        let mut archive = zip::ZipArchive::new(io::BufReader::new(file)).context("invalid zip file")?;
        for i in 0..archive.len() {
            let mut entry = archive.by_index(i)?;
            let Some(relative) = entry.enclosed_name() else { continue };
            let out = scratch.join(relative);
            if entry.is_dir() {
                fs::create_dir_all(&out)?;
                continue;
            }
            if let Some(parent) = out.parent() {
                fs::create_dir_all(parent)?;
            }
            io::copy(&mut entry, &mut fs::File::create(&out)?)?;
        }

        let song_dirs = find_song_dirs(&scratch)?;
        if song_dirs.is_empty() {
            bail!("the archive does not contain any .rlrr chart");
        }
        let mut installed = Vec::new();
        for dir in song_dirs {
            let name = if dir == scratch {
                fallback_name.clone()
            } else {
                dir.file_name().unwrap_or_default().to_string_lossy().into_owned()
            };
            let target = unique_dir(root, &sanitize(&name));
            fs::rename(&dir, &target).or_else(|_| copy_dir(&dir, &target))?;
            if let Some(id) = remote_id {
                let manifest = serde_json::to_vec(&Manifest { id: id.to_string() })?;
                fs::write(target.join(MANIFEST), manifest)?;
            }
            installed.push(target);
        }
        Ok(installed)
    })();
    let _ = fs::remove_dir_all(&scratch);
    result
}

/// Folders (including `dir` itself) that directly contain a chart.
fn find_song_dirs(dir: &Path) -> Result<Vec<PathBuf>> {
    let mut found = Vec::new();
    let mut has_chart = false;
    let mut children = Vec::new();
    for entry in fs::read_dir(dir)?.flatten() {
        let path = entry.path();
        if path.is_dir() {
            children.push(path);
        } else if path.extension().is_some_and(|e| e.eq_ignore_ascii_case("rlrr")) {
            has_chart = true;
        }
    }
    if has_chart {
        found.push(dir.to_path_buf());
    } else {
        children.sort();
        for child in children {
            found.extend(find_song_dirs(&child)?);
        }
    }
    Ok(found)
}

fn sanitize(name: &str) -> String {
    let clean: String = name
        .chars()
        .map(|c| if c.is_control() || "/\\:*?\"<>|".contains(c) { '_' } else { c })
        .collect();
    let clean = clean.trim().trim_start_matches('.').to_string();
    if clean.is_empty() { "song".into() } else { clean }
}

fn unique_dir(root: &Path, name: &str) -> PathBuf {
    let mut candidate = root.join(name);
    let mut n = 2;
    while candidate.exists() {
        candidate = root.join(format!("{name} ({n})"));
        n += 1;
    }
    candidate
}

fn copy_dir(from: &Path, to: &Path) -> io::Result<()> {
    fs::create_dir_all(to)?;
    for entry in fs::read_dir(from)?.flatten() {
        let target = to.join(entry.file_name());
        if entry.file_type()?.is_dir() {
            copy_dir(&entry.path(), &target)?;
        } else {
            fs::copy(entry.path(), target)?;
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Write;

    fn chart_json(title: &str) -> String {
        format!(r#"{{"recordingMetadata": {{"title": "{title}", "artist": "A", "coverImagePath": "c.png", "length": 10}}, "events": []}}"#)
    }

    fn make_zip(path: &Path, files: &[(&str, &str)]) {
        let mut zip = zip::ZipWriter::new(fs::File::create(path).unwrap());
        for (name, content) in files {
            zip.start_file(*name, zip::write::SimpleFileOptions::default()).unwrap();
            zip.write_all(content.as_bytes()).unwrap();
        }
        zip.finish().unwrap();
    }

    #[test]
    fn installs_and_scans_zip_songs() {
        let tmp = tempfile::tempdir().unwrap();
        let root = tmp.path().join("songs");
        fs::create_dir_all(&root).unwrap();

        let nested = tmp.path().join("nested.zip");
        make_zip(&nested, &[("My Song/My Song_Expert.rlrr", &chart_json("My Song")), ("My Song/My Song_Easy.rlrr", &chart_json("My Song")), ("My Song/c.png", "x")]);
        let flat = tmp.path().join("Flat.zip");
        make_zip(&flat, &[("x_Hard.rlrr", &chart_json("Flat"))]);

        install_zip(&nested, &root, Some("M1")).unwrap();
        install_zip(&flat, &root, None).unwrap();
        install_zip(&flat, &root, None).unwrap();

        let songs = scan(&root, None).unwrap();
        assert_eq!(songs.len(), 3);
        let mine = songs.iter().find(|s| s.title == "My Song").unwrap();
        assert_eq!(mine.remote_id.as_deref(), Some("M1"));
        assert_eq!(mine.difficulties.iter().map(|d| d.name.as_str()).collect::<Vec<_>>(), ["Easy", "Expert"]);
        assert!(mine.cover.is_some());
        assert!(root.join("Flat (2)").is_dir());

        delete(mine).unwrap();
        assert_eq!(scan(&root, None).unwrap().len(), 2);
    }

    #[test]
    fn rejects_archives_without_charts() {
        let tmp = tempfile::tempdir().unwrap();
        let zip = tmp.path().join("bad.zip");
        make_zip(&zip, &[("readme.txt", "hi")]);
        assert!(install_zip(&zip, tmp.path(), None).is_err());
        assert_eq!(fs::read_dir(tmp.path()).unwrap().count(), 1);
    }
}
