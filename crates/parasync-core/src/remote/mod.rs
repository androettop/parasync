//! Remote song repositories described by a YAML config.
//!
//! A config maps an arbitrary JSON search API to ParaSync songs. Values that
//! start with `~` are expressions (see [`expr`]); anything else is a literal.

pub mod expr;

use crate::http;
use anyhow::{bail, Context, Result};
use serde::{Deserialize, Serialize};
use serde_json::{json, Map, Value};
use std::collections::BTreeMap;

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct RepoConfig {
    pub display_name: String,
    pub name: String,
    /// Expression evaluated with `query`, `page`, `pageSize`, `sortBy`, `sortDirection`.
    pub search_url: String,
    #[serde(default)]
    pub headers: Vec<BTreeMap<String, String>>,
    pub response: ResponseConfig,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct ResponseConfig {
    /// Expression evaluated with `response`, must return the list of songs.
    pub songs_array: String,
    /// One expression per [`RemoteSong`] field, evaluated with `song`.
    pub fields: BTreeMap<String, String>,
}

pub const FIELDS: &[&str] =
    &["id", "uploadedAt", "uploadedBy", "title", "artist", "downloads", "coverUrl", "difficulties", "downloadUrl"];

#[derive(Debug, Clone, PartialEq, Default)]
pub struct RemoteSong {
    pub id: String,
    pub uploaded_at: String,
    pub uploaded_by: String,
    pub title: String,
    pub artist: String,
    pub downloads: u64,
    pub cover_url: Option<String>,
    pub difficulties: Vec<String>,
    pub download_url: String,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
pub enum SortBy {
    #[default]
    UploadedAt,
    Downloads,
    Title,
    Artist,
    UploadedBy,
}

impl SortBy {
    pub const ALL: [SortBy; 5] =
        [SortBy::UploadedAt, SortBy::Downloads, SortBy::Title, SortBy::Artist, SortBy::UploadedBy];

    pub fn key(self) -> &'static str {
        match self {
            SortBy::UploadedAt => "uploadedAt",
            SortBy::Downloads => "downloads",
            SortBy::Title => "title",
            SortBy::Artist => "artist",
            SortBy::UploadedBy => "uploadedBy",
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            SortBy::UploadedAt => "Newest",
            SortBy::Downloads => "Popular",
            SortBy::Title => "Title",
            SortBy::Artist => "Artist",
            SortBy::UploadedBy => "Charter",
        }
    }

    /// Natural direction for this sort.
    pub fn direction(self) -> &'static str {
        match self {
            SortBy::UploadedAt | SortBy::Downloads => "desc",
            _ => "asc",
        }
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct SearchParams {
    pub query: String,
    /// 1-based.
    pub page: u32,
    pub page_size: u32,
    pub sort_by: SortBy,
}

impl RepoConfig {
    pub fn from_yaml(text: &str) -> Result<Self> {
        let config: RepoConfig = serde_yaml::from_str(text).context("invalid YAML")?;
        config.validate()?;
        Ok(config)
    }

    pub fn validate(&self) -> Result<()> {
        if self.name.trim().is_empty() || self.display_name.trim().is_empty() {
            bail!("`name` and `display_name` are required");
        }
        if !self.search_url.trim_start().starts_with('~') {
            bail!("`search_url` must be an expression starting with ~");
        }
        if !self.response.songs_array.trim_start().starts_with('~') {
            bail!("`response.songs_array` must be an expression starting with ~");
        }
        for field in self.response.fields.keys() {
            if !FIELDS.contains(&field.as_str()) {
                bail!("unknown field `{field}` in response.fields");
            }
        }
        for field in FIELDS {
            if !self.response.fields.contains_key(*field) {
                bail!("missing field `{field}` in response.fields");
            }
        }
        Ok(())
    }

    pub fn search_url(&self, params: &SearchParams) -> Result<String> {
        let vars = json!({
            "query": params.query,
            "page": params.page,
            "pageSize": params.page_size,
            "sortBy": params.sort_by.key(),
            "sortDirection": params.sort_by.direction(),
        });
        let vars = vars.as_object().expect("object");
        Ok(expr::to_text(&field(&self.search_url, vars).context("search_url")?))
    }

    fn headers(&self, params: &SearchParams) -> Result<Vec<(String, String)>> {
        let vars = json!({ "query": params.query, "page": params.page, "pageSize": params.page_size });
        let vars = vars.as_object().expect("object");
        let mut out = Vec::new();
        for header in &self.headers {
            for (k, v) in header {
                out.push((k.clone(), expr::to_text(&field(v, vars)?)));
            }
        }
        Ok(out)
    }

    /// Maps a JSON response to songs.
    pub fn parse_response(&self, response: Value) -> Result<Vec<RemoteSong>> {
        let mut vars = Map::new();
        vars.insert("response".into(), response);
        let items = match field(&self.response.songs_array, &vars).context("songs_array")? {
            Value::Array(items) => items,
            Value::Null => Vec::new(),
            other => bail!("songs_array must return a list, got {other}"),
        };
        items.into_iter().map(|song| self.map_song(song)).collect()
    }

    fn map_song(&self, song: Value) -> Result<RemoteSong> {
        let mut vars = Map::new();
        vars.insert("song".into(), song);
        let get = |name: &str| -> Result<Value> {
            let source = self.response.fields.get(name).map(String::as_str).unwrap_or("");
            field(source, &vars).with_context(|| format!("field `{name}`"))
        };
        let text = |name: &str| -> Result<String> { Ok(expr::to_text(&get(name)?).trim().to_string()) };
        let cover = text("coverUrl")?;
        let mut difficulties: Vec<String> = match get("difficulties")? {
            Value::Array(items) => items.iter().map(expr::to_text).filter(|d| !d.is_empty()).collect(),
            Value::String(s) => s.split(',').map(|d| d.trim().to_string()).filter(|d| !d.is_empty()).collect(),
            _ => Vec::new(),
        };
        difficulties.sort_by_key(|d| crate::library::difficulty_rank(d));
        Ok(RemoteSong {
            id: text("id")?,
            uploaded_at: text("uploadedAt")?,
            uploaded_by: text("uploadedBy")?,
            title: text("title")?,
            artist: text("artist")?,
            downloads: expr::to_number(&get("downloads")?).max(0.0) as u64,
            cover_url: Some(cover).filter(|c| c.starts_with("http")),
            difficulties,
            download_url: text("downloadUrl")?,
        })
    }

    /// Blocking search.
    pub fn search(&self, params: &SearchParams) -> Result<Vec<RemoteSong>> {
        let url = self.search_url(params)?;
        let response = http::get_json(&url, &self.headers(params)?)?;
        self.parse_response(response)
    }
}

/// Evaluates a config value: `~expression` or a literal string.
fn field(source: &str, vars: &Map<String, Value>) -> Result<Value> {
    match source.trim_start().strip_prefix('~') {
        Some(expression) => expr::eval(expression, vars),
        None => Ok(Value::String(source.to_string())),
    }
}

/// Config for servers that implement the common song-server API.
/// `domain` is the bare host name, e.g. `sampleapi.com`.
pub fn compatible_server_config(display_name: &str, domain: &str) -> String {
    let name = display_name.replace('\'', "");
    let domain = domain.trim().trim_end_matches('/');
    format!(
        r#"display_name: {name}
name: {domain}
search_url: |
  ~'https://{domain}/api/maps?' ||
  'query=' || encodeURIComponent(query) ||
  '&limit=' || pageSize ||
  '&offset=' || ((page - 1) * pageSize) ||
  '&sort=' ||
  case(
    sortBy,
    ['uploadedAt', 'title', 'artist', 'uploadedBy', 'downloads'],
    ['submissionDate', 'title', 'artist', 'author', 'downloadCount']
  ) ||
  '&sortDirection=' || sortDirection
response:
  songs_array: ~response.maps
  fields:
    id: ~song.id
    uploadedAt: ~song.submissionDate
    uploadedBy: ~coalesce(song.author, '')
    title: ~song.title
    artist: ~coalesce(song.artist, '')
    downloads: ~coalesce(song.downloadCount, 0)
    coverUrl: |
      ~song.albumArt
        ? 'https://maps.{domain}/albumArt/' || song.id || '/' || encodeURIComponent(song.albumArt)
        : ''
    downloadUrl: ~'https://maps.{domain}/maps/' || song.id || '.zip'
    difficulties: ~map(getFn('difficultyName'), coalesce(song.difficulties, []))
"#
    )
}

/// Validates a bare domain such as `example.com`.
pub fn is_valid_domain(domain: &str) -> bool {
    let d = domain.trim();
    d.len() <= 253
        && d.contains('.')
        && d.split('.').all(|label| {
            !label.is_empty()
                && label.len() <= 63
                && !label.starts_with('-')
                && !label.ends_with('-')
                && label.chars().all(|c| c.is_ascii_alphanumeric() || c == '-')
        })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn compatible_template_round_trip() {
        let config = RepoConfig::from_yaml(&compatible_server_config("Sample", "sampleapi.com")).unwrap();
        let url = config
            .search_url(&SearchParams {
                query: "metal band".into(),
                page: 2,
                page_size: 20,
                sort_by: SortBy::Downloads,
            })
            .unwrap();
        assert_eq!(
            url,
            "https://sampleapi.com/api/maps?query=metal%20band&limit=20&offset=20&sort=downloadCount&sortDirection=desc"
        );

        let response = json!({"success": true, "maps": [{
            "id": "M1", "submissionDate": "2024-01-01", "title": "T", "artist": "A", "author": null,
            "downloadCount": 7, "albumArt": "cover art.png",
            "difficulties": [{"difficultyName": "Easy"}, {"difficultyName": "Expert"}]
        }, {"id": "M2", "title": "U", "albumArt": null, "difficulties": null}]});
        let songs = config.parse_response(response).unwrap();
        assert_eq!(songs.len(), 2);
        assert_eq!(songs[0].cover_url.as_deref(), Some("https://maps.sampleapi.com/albumArt/M1/cover%20art.png"));
        assert_eq!(songs[0].download_url, "https://maps.sampleapi.com/maps/M1.zip");
        assert_eq!(songs[0].difficulties, ["Easy", "Expert"]);
        assert_eq!(songs[0].downloads, 7);
        assert_eq!(songs[1].cover_url, None);
        assert!(songs[1].difficulties.is_empty());
    }

    #[test]
    fn validates_configs() {
        assert!(RepoConfig::from_yaml("display_name: x").is_err());
        assert!(is_valid_domain("sampleapi.com"));
        assert!(!is_valid_domain("https://sampleapi.com"));
        assert!(!is_valid_domain("sampleapi"));
    }

    /// Live check against a real server: `PARASYNC_TEST_DOMAIN=host cargo test -- --ignored`.
    #[test]
    #[ignore]
    fn live_search() {
        let domain = std::env::var("PARASYNC_TEST_DOMAIN").expect("PARASYNC_TEST_DOMAIN");
        let config = RepoConfig::from_yaml(&compatible_server_config("Live", &domain)).unwrap();
        for sort_by in SortBy::ALL {
            let songs = config.search(&SearchParams { query: String::new(), page: 1, page_size: 5, sort_by }).unwrap();
            assert!(!songs.is_empty(), "{sort_by:?}");
            assert!(songs.iter().all(|s| !s.id.is_empty() && s.download_url.ends_with(".zip")));
        }
    }
}
