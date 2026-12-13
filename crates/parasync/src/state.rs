//! Application state shared by every screen.

use crate::i18n::{error, t, t_count, t_with};
use crate::platform::Paths;
use gpui::{App, AppContext, Context, Entity, PathPromptOptions, SharedString, Task};
use parasync_core::downloads::{self, Progress};
use parasync_core::library::{self, LocalSong};
use parasync_core::remote::RemoteSong;
use parasync_core::scoring::{Record, RecordBook};
use parasync_core::settings::Settings;
use parasync_core::thumbnails;
use std::collections::{BTreeMap, HashMap, HashSet};
use std::path::PathBuf;
use std::sync::Arc;
use std::time::Duration;

pub fn hash(text: &str) -> u64 {
    downloads::stable_hash(text)
}

#[derive(Clone)]
pub struct Toast {
    pub message: SharedString,
    pub error: bool,
}

pub struct Download {
    pub progress: Arc<Progress>,
}

#[derive(Clone)]
enum Cover {
    Loading,
    Ready(PathBuf),
    Failed,
}

pub struct AppState {
    pub paths: Paths,
    pub settings: Settings,
    /// Best score of every song difficulty.
    pub records: RecordBook,
    pub songs: Vec<Arc<LocalSong>>,
    pub scanning: bool,
    pub downloads: BTreeMap<String, Download>,
    pub toast: Option<Toast>,
    covers: HashMap<String, Cover>,
    toast_task: Option<Task<()>>,
    poll_task: Option<Task<()>>,
    scan_task: Option<Task<()>>,
}

impl AppState {
    pub fn new(cx: &mut App) -> Entity<Self> {
        let paths = crate::platform::paths();
        let settings = Settings::load(&paths.settings);
        crate::i18n::set_language(settings.language.as_deref());
        let records = RecordBook::load(&paths.records());
        cx.new(|cx| {
            let mut state = Self {
                paths,
                settings,
                records,
                songs: Vec::new(),
                scanning: false,
                downloads: BTreeMap::new(),
                toast: None,
                covers: HashMap::new(),
                toast_task: None,
                poll_task: None,
                scan_task: None,
            };
            library::clean_scratch(&state.songs_dir());
            state.rescan(cx);
            state
        })
    }

    pub fn songs_dir(&self) -> PathBuf {
        self.settings.songs_dir.clone().unwrap_or_else(|| self.paths.default_songs.clone())
    }

    pub fn rescan(&mut self, cx: &mut Context<Self>) {
        self.scanning = true;
        let root = self.songs_dir();
        let thumbs = self.paths.thumbnails();
        cx.notify();
        self.scan_task = Some(cx.spawn(async move |this, cx| {
            let result = cx.background_executor().spawn(async move { library::scan(&root, Some(&thumbs)) }).await;
            this.update(cx, |this, cx| {
                this.scanning = false;
                match result {
                    Ok(songs) => this.songs = songs.into_iter().map(Arc::new).collect(),
                    Err(err) => this.show_error(error("toast.library_failed", &err), cx),
                }
                cx.notify();
            })
            .ok();
        }));
    }

    pub fn update_settings(&mut self, cx: &mut Context<Self>, f: impl FnOnce(&mut Settings)) {
        let old_dir = self.songs_dir();
        let old_language = self.settings.language.clone();
        f(&mut self.settings);
        if self.settings.language != old_language {
            crate::i18n::set_language(self.settings.language.as_deref());
            cx.refresh_windows();
        }
        if let Err(err) = self.settings.save(&self.paths.settings) {
            self.show_error(error("toast.settings_failed", &err), cx);
        }
        if self.songs_dir() != old_dir {
            self.rescan(cx);
        }
        cx.notify();
    }

    /// Stores a finished run. Returns true when it is a new best.
    pub fn submit_record(&mut self, song: &str, difficulty: &str, record: Record, cx: &mut Context<Self>) -> bool {
        let best = self.records.submit(song, difficulty, record);
        if best {
            if let Err(err) = self.records.save(&self.paths.records()) {
                self.show_error(error("toast.score_failed", &err), cx);
            }
            cx.notify();
        }
        best
    }

    pub fn show_message(&mut self, message: impl Into<SharedString>, cx: &mut Context<Self>) {
        self.set_toast(Toast { message: message.into(), error: false }, cx);
    }

    pub fn show_error(&mut self, message: impl Into<SharedString>, cx: &mut Context<Self>) {
        self.set_toast(Toast { message: message.into(), error: true }, cx);
    }

    fn set_toast(&mut self, toast: Toast, cx: &mut Context<Self>) {
        let seconds = if toast.error { 5 } else { 3 };
        self.toast = Some(toast);
        cx.notify();
        self.toast_task = Some(cx.spawn(async move |this, cx| {
            cx.background_executor().timer(Duration::from_secs(seconds)).await;
            this.update(cx, |this, cx| {
                this.toast = None;
                cx.notify();
            })
            .ok();
        }));
    }

    pub fn dismiss_toast(&mut self, cx: &mut Context<Self>) {
        self.toast = None;
        self.toast_task = None;
        cx.notify();
    }

    pub fn delete_song(&mut self, song: &Arc<LocalSong>, cx: &mut Context<Self>) {
        match library::delete(song) {
            Ok(()) => {
                self.songs.retain(|s| s.key != song.key);
                self.show_message(t_with("toast.deleted", &[("title", &song.title)]), cx);
            }
            Err(err) => self.show_error(error("toast.delete_failed", &err), cx),
        }
    }

    /// Asks for one or more `.zip` files and installs them.
    pub fn import_songs(&mut self, cx: &mut Context<Self>) {
        let picked = cx.prompt_for_paths(PathPromptOptions {
            files: true,
            directories: false,
            multiple: true,
            prompt: Some(t("dialog.import_songs")),
        });
        let root = self.songs_dir();
        cx.spawn(async move |this, cx| {
            let Ok(Ok(Some(paths))) = picked.await else {
                return;
            };
            this.update(cx, |this, cx| this.show_message(t("toast.importing"), cx)).ok();
            let results = cx
                .background_executor()
                .spawn(async move {
                    paths
                        .iter()
                        .map(|path| {
                            let installed = library::install_zip(path, &root, None);
                            // Android hands us private copies of the picked files.
                            if cfg!(target_os = "android") {
                                let _ = std::fs::remove_file(path);
                            }
                            installed
                        })
                        .collect::<Vec<_>>()
                })
                .await;
            this.update(cx, |this, cx| {
                let installed: usize = results.iter().filter_map(|r| r.as_ref().ok()).map(Vec::len).sum();
                let first_error = results.iter().find_map(|r| r.as_ref().err());
                match (installed, first_error) {
                    (0, Some(err)) => this.show_error(error("toast.import_failed", &err), cx),
                    (n, _) => this.show_message(t_count("toast.imported", n), cx),
                }
                this.rescan(cx);
            })
            .ok();
        })
        .detach();
    }

    /// Lets desktop users choose where songs are stored.
    pub fn choose_songs_dir(&mut self, cx: &mut Context<Self>) {
        let picked = cx.prompt_for_paths(PathPromptOptions {
            files: false,
            directories: true,
            multiple: false,
            prompt: Some(t("dialog.use_folder")),
        });
        cx.spawn(async move |this, cx| {
            if let Ok(Ok(Some(mut paths))) = picked.await {
                if let Some(dir) = paths.pop() {
                    this.update(cx, |this, cx| this.update_settings(cx, |s| s.songs_dir = Some(dir))).ok();
                }
            }
        })
        .detach();
    }

    pub fn installed_remote_ids(&self) -> HashSet<String> {
        self.songs.iter().filter_map(|s| s.remote_id.clone()).collect()
    }

    pub fn start_download(&mut self, song: RemoteSong, cx: &mut Context<Self>) {
        if self.downloads.contains_key(&song.id) || song.download_url.is_empty() {
            return;
        }
        let progress = Arc::new(Progress::default());
        self.downloads.insert(song.id.clone(), Download { progress: progress.clone() });
        self.ensure_polling(cx);
        let root = self.songs_dir();
        cx.notify();
        cx.spawn(async move |this, cx| {
            let (url, id) = (song.download_url.clone(), song.id.clone());
            let result = cx
                .background_executor()
                .spawn(async move { downloads::download_song(&url, &root, &id, &progress) })
                .await;
            this.update(cx, |this, cx| {
                this.downloads.remove(&song.id);
                match result {
                    Ok(_) => this.show_message(t_with("toast.ready", &[("title", &song.title)]), cx),
                    Err(err) if err.to_string() == "cancelled" => {}
                    Err(err) => this.show_error(error("toast.download_failed", &err), cx),
                }
                this.rescan(cx);
            })
            .ok();
        })
        .detach();
    }

    pub fn cancel_download(&mut self, id: &str) {
        if let Some(download) = self.downloads.get(id) {
            download.progress.cancel();
        }
    }

    /// Repaints while downloads are running so progress bars move.
    fn ensure_polling(&mut self, cx: &mut Context<Self>) {
        if self.poll_task.is_some() {
            return;
        }
        self.poll_task = Some(cx.spawn(async move |this, cx| loop {
            cx.background_executor().timer(Duration::from_millis(200)).await;
            let keep_going = this
                .update(cx, |this, cx| {
                    cx.notify();
                    let active = !this.downloads.is_empty();
                    if !active {
                        this.poll_task = None;
                    }
                    active
                })
                .unwrap_or(false);
            if !keep_going {
                break;
            }
        }));
    }

    /// Thumbnail of a remote cover; fetched in the background on first use.
    pub fn remote_cover(&mut self, url: &str, cx: &mut Context<Self>) -> Option<PathBuf> {
        match self.covers.get(url) {
            Some(Cover::Ready(path)) => return Some(path.clone()),
            Some(_) => return None,
            None => {}
        }
        self.covers.insert(url.to_string(), Cover::Loading);
        let (url, covers, thumbs) = (url.to_string(), self.paths.remote_covers(), self.paths.thumbnails());
        cx.spawn(async move |this, cx| {
            let key = url.clone();
            let result = cx
                .background_executor()
                .spawn(async move {
                    let file = downloads::cached_file(&url, &covers)?;
                    thumbnails::thumbnail(&file, &thumbs)
                })
                .await;
            this.update(cx, |this, cx| {
                let cover = result.map_or(Cover::Failed, Cover::Ready);
                this.covers.insert(key, cover);
                cx.notify();
            })
            .ok();
        })
        .detach();
        None
    }
}
