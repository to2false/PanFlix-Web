use super::{Episode, Error, matcher};
use async_trait::async_trait;
use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};
use std::num::NonZeroU32;

#[derive(Clone, Deserialize, Serialize)]
#[serde(default)]
pub struct Settings {
    pub tmdb: String,
    pub cookie: String,
    pub proxy: String,
    pub telegram: bool,
    pub channels: Vec<String>,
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
            *channel = channel
                .trim()
                .trim_end_matches('/')
                .trim_start_matches("https://t.me/")
                .trim_start_matches("s/")
                .trim_start_matches('@')
                .to_ascii_lowercase();
            if channel.is_empty()
                || !channel
                    .bytes()
                    .all(|b| b.is_ascii_alphanumeric() || b == b'_')
            {
                return Err(Error::Invalid("频道请填写公开用户名或 t.me 链接".into()));
            }
        }
        self.channels.sort();
        self.channels.dedup();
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
}

#[derive(Clone, Serialize, Deserialize)]
pub struct File {
    pub fid: String,
    #[serde(rename = "file_name")]
    pub name: String,
    pub dir: bool,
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
}
#[async_trait]
pub trait Drive: Send + Sync {
    async fn directory(&self, path: &str) -> Result<Directory, Error>;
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
