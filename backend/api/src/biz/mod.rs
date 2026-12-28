mod matcher;
pub mod nas;
mod preview;
mod remote;
mod schedule;
mod sync;
pub use remote::*;
pub use schedule::*;
pub use sync::*;

use matcher::Rules;
pub use preview::*;
use serde::{Deserialize, Serialize};
use std::num::NonZeroU32;
use thiserror::Error;

#[derive(Debug, Error)]
pub enum Error {
    #[error("{0}")]
    Invalid(String),
    #[error("该季度已有订阅")]
    Duplicate,
    #[error("订阅不存在")]
    Missing,
    #[error("数据库操作失败")]
    Storage,
    #[error("{0}")]
    TransferRejected(String),
    #[error("{0}")]
    External(String),
}

#[derive(Deserialize, Serialize)]
pub struct Subscription<Start = NonZeroU32> {
    pub tmdb_id: NonZeroU32,
    pub title: String,
    pub season: u16,
    pub keyword: String,
    #[serde(deserialize_with = "Deserialize::deserialize")]
    pub directory: Option<String>,
    pub start: Start,
    #[serde(default)]
    pub filter: String,
    #[serde(default = "default_template")]
    pub template: String,
    pub interval_minutes: Option<NonZeroU32>,
    pub window: Option<CheckWindow>,
    pub enabled: bool,
    #[serde(default)]
    pub poster: Option<String>,
    #[serde(default)]
    pub use_defaults: bool,
}

fn default_template() -> String {
    matcher::DEFAULT_TEMPLATE.into()
}

impl<Start> Subscription<Start> {
    pub fn require_directory(&self) -> Result<&str, Error> {
        self.directory
            .as_deref()
            .ok_or_else(|| Error::Invalid("请先关联网盘目录".into()))
    }

    pub fn validate(&mut self) -> Result<Rules, Error> {
        self.title = self.title.trim().to_string();
        self.keyword = self.keyword.trim().to_string();
        if self.title.is_empty() || self.keyword.is_empty() {
            return Err(Error::Invalid("剧名和关键词不能为空".into()));
        }
        if let Some(path) = &mut self.directory {
            *path = path.trim().to_owned();
            if !path.starts_with('/') {
                return Err(Error::Invalid("保存目录须以 / 开头".into()));
            }
        } else if self.enabled {
            return Err(Error::Invalid("请先关联网盘目录".into()));
        }
        if let Some(window) = &self.window {
            window.validate()?;
        }
        Rules::new(&self.title, self.season, &self.filter, &self.template).map_err(Error::Invalid)
    }
}

#[derive(Serialize)]
pub struct Entry<P = Progress> {
    pub id: i64,
    #[serde(flatten)]
    pub subscription: Subscription,
    pub last: Option<Summary>,
    pub progress: Option<P>,
}

#[derive(Serialize)]
pub struct EpisodeProgress {
    pub searched: Option<usize>,
    pub progress: Progress,
    pub matches: Vec<Match>,
    pub stale: bool,
}

pub trait Repository: nas::NasRepository + Send + Sync {
    fn settings(&self) -> Result<Settings, Error>;
    fn configure(&self, settings: &Settings) -> Result<(), Error>;
    fn refresh_quark_cookie(&self, previous: &str, updated: &str) -> Result<(), Error>;
    fn set_directory(&self, id: i64, link: Option<(&str, &Progress)>) -> Result<(), Error>;
    fn record(&self, id: i64, task: &Task) -> Result<(), Error>;
    fn history(&self, id: Option<i64>) -> Result<Vec<Task>, Error>;
    fn list(&self) -> Result<Vec<Entry>, Error>;
    fn episode_progress(&self, id: i64) -> Result<EpisodeProgress, Error>;
    fn save(&self, id: Option<i64>, subscription: &Subscription) -> Result<i64, Error>;
    fn delete(&self, id: i64) -> Result<(), Error>;
}
