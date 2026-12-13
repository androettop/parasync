//! Platform specific locations.

use std::path::PathBuf;

#[derive(Debug, Clone)]
pub struct Paths {
    /// Default library folder.
    pub default_songs: PathBuf,
    /// Cache for thumbnails and remote covers.
    pub cache: PathBuf,
    pub settings: PathBuf,
}

impl Paths {
    pub fn thumbnails(&self) -> PathBuf {
        self.cache.join("thumbnails")
    }

    pub fn remote_covers(&self) -> PathBuf {
        self.cache.join("covers")
    }

    /// Best scores, stored next to the settings.
    pub fn records(&self) -> PathBuf {
        self.settings.with_file_name("records.json")
    }
}

/// Keeps the screen from sleeping, for songs played hands-free. Desktop
/// screens stay on while audio plays, so only Android needs it.
#[cfg(target_os = "android")]
pub fn keep_screen_on(on: bool) {
    use gpui_mobile::android::jni::{activity, with_env};
    let result = with_env(|env| {
        let activity = activity(env)?;
        env.call_method(&activity, jni::jni_str!("keepScreenOn"), jni::jni_sig!("(Z)V"), &[jni::JValue::Bool(on)])
            .map(|_| ())
            .map_err(|e| {
                env.exception_clear();
                e.to_string()
            })
    });
    if let Err(err) = result {
        log::warn!("keep screen on: {err}");
    }
}

#[cfg(not(target_os = "android"))]
pub fn keep_screen_on(_on: bool) {}

#[cfg(target_os = "android")]
pub fn paths() -> Paths {
    let app = gpui_mobile::android::jni::android_app();
    let internal =
        app.as_ref().and_then(|a| a.internal_data_path()).unwrap_or_else(|| PathBuf::from("/data/local/tmp/parasync"));
    // App-specific external storage needs no permission and has more room.
    let external = app.as_ref().and_then(|a| a.external_data_path()).unwrap_or_else(|| internal.clone());
    let cache = internal.parent().map(|p| p.join("cache")).unwrap_or_else(|| internal.join("cache"));
    Paths {
        default_songs: external.join("songs"),
        cache: cache.join("parasync"),
        settings: internal.join("settings.json"),
    }
}

#[cfg(not(target_os = "android"))]
pub fn paths() -> Paths {
    let home = std::env::var_os("HOME")
        .or_else(|| std::env::var_os("USERPROFILE"))
        .map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from("."));
    let data = std::env::var_os("XDG_DATA_HOME")
        .map(PathBuf::from)
        .unwrap_or_else(|| {
            if cfg!(target_os = "macos") {
                home.join("Library/Application Support")
            } else if cfg!(windows) {
                std::env::var_os("APPDATA").map(PathBuf::from).unwrap_or_else(|| home.clone())
            } else {
                home.join(".local/share")
            }
        })
        .join("ParaSync");
    let cache =
        std::env::var_os("XDG_CACHE_HOME")
            .map(PathBuf::from)
            .unwrap_or_else(|| {
                if cfg!(unix) && !cfg!(target_os = "macos") {
                    home.join(".cache")
                } else {
                    data.join("cache")
                }
            })
            .join("parasync");
    Paths { default_songs: home.join("ParaSync Songs"), cache, settings: data.join("settings.json") }
}

/// Opens a link in the system browser.
pub fn open_url(cx: &gpui::App, url: &str) {
    #[cfg(target_os = "android")]
    {
        let _ = cx;
        let _ = gpui_mobile::packages::url_launcher::launch_url(url);
    }
    #[cfg(not(target_os = "android"))]
    cx.open_url(url);
}
