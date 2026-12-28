use super::{Episode, Error, Repository, matcher};
use async_trait::async_trait;
use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};
use std::num::NonZeroU32;

#[derive(Clone, Deserialize, Serialize)]
pub struct Channel {
    pub id: String,
    #[serde(default)]
    pub name: String,
    pub enabled: bool,
}

fn deserialize_channels<'de, D: serde::Deserializer<'de>>(d: D) -> Result<Vec<Channel>, D::Error> {
    #[derive(Deserialize)]
    #[serde(untagged)]
    enum Entry {
        Legacy(String),
        Channel(Channel),
    }
    Ok(Vec::<Entry>::deserialize(d)?
        .into_iter()
        .map(|entry| match entry {
            Entry::Legacy(id) => Channel {
                id,
                name: String::new(),
                enabled: true,
            },
            Entry::Channel(channel) => channel,
        })
        .collect())
}

#[derive(Clone, Deserialize, Serialize)]
#[serde(default)]
pub struct Settings {
    pub tmdb: String,
    pub cookie: String,
    pub proxy: String,
    pub telegram: bool,
    #[serde(deserialize_with = "deserialize_channels")]
    pub channels: Vec<Channel>,
    pub directory: String,
    pub interval_minutes: NonZeroU32,
    pub filter: String,
    pub template: String,
}

impl Default for Settings {
    fn default() -> Self {
        Self {
            tmdb: String::new(),
            cookie: String::new(),
            proxy: String::new(),
            telegram: true,
            channels: vec![],
            directory: "/".into(),
            interval_minutes: NonZeroU32::new(60).unwrap(),
            filter: String::new(),
            template: matcher::DEFAULT_TEMPLATE.into(),
        }
    }
}

impl Settings {
    pub fn validate(&mut self) -> Result<(), Error> {
        matcher::Rules::new("示例", 1, &self.filter, &self.template).map_err(Error::Invalid)?;
        self.directory = self.directory.trim().into();
        if !self.directory.starts_with('/') {
            return Err(Error::Invalid("默认目录须以 / 开头".into()));
        }
        for channel in &mut self.channels {
            channel.name = channel.name.trim().to_string();
            channel.id = channel
                .id
                .trim()
                .trim_end_matches('/')
                .trim_start_matches("https://t.me/")
                .trim_start_matches("s/")
                .trim_start_matches('@')
                .to_ascii_lowercase();
            if channel.id.is_empty()
                || !channel
                    .id
                    .bytes()
                    .all(|b| b.is_ascii_alphanumeric() || b == b'_')
            {
                return Err(Error::Invalid("频道请填写公开用户名或 t.me 链接".into()));
            }
        }
        self.channels.sort_by(|a, b| a.id.cmp(&b.id));
        self.channels.dedup_by(|a, b| a.id == b.id);
        if !self.proxy.is_empty()
            && !url::Url::parse(&self.proxy).is_ok_and(|u| {
                u.host().is_some() && matches!(u.scheme(), "http" | "https" | "socks5" | "socks5h")
            })
        {
            return Err(Error::Invalid(
                "请填写有效的 HTTP 或 SOCKS5 代理地址".into(),
            ));
        }
        Ok(())
    }
}

#[derive(Serialize, Deserialize)]
pub struct Show {
    pub id: NonZeroU32,
    pub name: String,
    pub original_name: String,
    pub first_air_date: Option<String>,
    pub overview: String,
    pub poster_path: Option<String>,
}
#[derive(Serialize, Deserialize)]
pub struct SeasonInfo {
    pub season_number: u16,
    pub name: String,
    pub episode_count: u32,
    pub air_date: Option<chrono::NaiveDate>,
}
#[derive(Serialize, Deserialize)]
pub struct Series {
    pub status: String,
    pub seasons: Vec<SeasonInfo>,
}
#[derive(Serialize, Deserialize)]
pub struct Season {
    pub episodes: Vec<Episode>,
    pub ended: bool,
}

#[derive(Clone, Serialize, Deserialize)]
pub struct Link {
    pub share_url: String,
    #[serde(default)]
    pub share_code: String,
}
#[derive(Serialize)]
pub struct Resource {
    pub title: String,
    pub description: String,
    pub channel: String,
    pub published_at: DateTime<Utc>,
    #[serde(flatten)]
    pub link: Link,
    pub source: &'static str,
    pub drive_type: &'static str,
}
#[derive(Serialize, Default)]
pub struct Results {
    pub resources: Vec<Resource>,
    pub warnings: Vec<String>,
    pub next: std::collections::BTreeMap<String, u64>,
}

#[derive(Clone, Serialize, Deserialize)]
pub struct File {
    pub fid: String,
    #[serde(rename = "file_name")]
    pub name: String,
    pub dir: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub size: Option<u64>,
    #[serde(default)]
    pub path: String,
    #[serde(default, skip_serializing)]
    pub share_fid_token: String,
}
#[derive(Serialize)]
pub struct Directory {
    pub fid: String,
    pub files: Vec<File>,
}
#[derive(Serialize)]
pub struct FilePage {
    pub files: Vec<File>,
    pub has_more: bool,
}
pub struct Shared {
    pub id: String,
    pub token: String,
    pub files: Vec<File>,
}
pub enum TransferOutcome {
    Saved(String),
    NotSaved,
    Unconfirmed,
}

#[async_trait]
pub trait Metadata: Send + Sync {
    async fn shows(&self, keyword: &str) -> Result<Vec<Show>, Error>;
    async fn series(&self, id: NonZeroU32) -> Result<Series, Error>;
    async fn season(&self, id: NonZeroU32, number: u16) -> Result<Season, Error>;
}
#[async_trait]
pub trait SearchSource: Send + Sync {
    async fn search(&self, keyword: &str) -> Result<Results, Error>;
    async fn search_page(
        &self,
        keyword: &str,
        channel: Option<&str>,
        before: Option<u64>,
    ) -> Result<Results, Error>;
}
pub type FileStream = futures_util::stream::BoxStream<'static, Result<axum::body::Bytes, Error>>;

pub struct DownloadSource {
    pub size: Option<u64>,
    pub stream: FileStream,
}

#[async_trait]
pub trait Drive: Send + Sync {
    async fn download(
        &self,
        fid: &str,
        size: Option<u64>,
        repo: &dyn Repository,
    ) -> Result<DownloadSource, Error>;
    async fn directory(&self, path: &str) -> Result<Directory, Error>;
    async fn open_share(&self, link: &Link) -> Result<Shared, Error>;
    async fn share_page(
        &self,
        share: &Shared,
        folder: &str,
        page: NonZeroU32,
    ) -> Result<FilePage, Error>;
    async fn resolve(&self, link: &Link) -> Result<Shared, Error>;
    async fn transfer(
        &self,
        share: &Shared,
        files: &[&File],
        dest: &str,
    ) -> Result<Vec<TransferOutcome>, Error>;
    async fn rename(&self, fid: &str, name: &str) -> Result<(), Error>;
}
pub trait Remote: Metadata + SearchSource + Drive {}
