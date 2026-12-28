use super::{Error, Saved};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use url::Url;

pub const WEBDAV: u8 = 1;
pub const SMB: u8 = 2;
pub const WAITING: u8 = 0;
pub const RUNNING: u8 = 1;
pub const DONE: u8 = 2;
pub const FAILED: u8 = 3;
pub const PAUSED: u8 = 4;
pub const DETACHED: u8 = 5;

#[derive(Deserialize, Serialize)]
pub struct Storage {
    pub id: Option<i64>,
    pub name: String,
    pub kind: u8,
    pub address: String,
    #[serde(default)]
    pub username: String,
    #[serde(default, skip_serializing)]
    pub password: String,
    pub directory: String,
}

pub fn valid_name(s: &str) -> bool {
    !s.trim().is_empty()
        && !matches!(s, "." | "..")
        && !s.contains(['/', '\\', ':'])
        && !s.chars().any(char::is_control)
}

pub fn folder(s: &str) -> Result<String, Error> {
    if !s.starts_with('/') || !s.split('/').filter(|v| !v.is_empty()).all(valid_name) {
        return Err(Error::Invalid(
            "目录须以 / 开头，不能包含相对路径或无效字符".into(),
        ));
    }
    let parts = s.split('/').filter(|v| !v.is_empty()).collect::<Vec<_>>();
    Ok(if parts.is_empty() {
        "/".into()
    } else {
        format!("/{}/", parts.join("/"))
    })
}

impl Storage {
    pub fn url(&self) -> Result<Url, Error> {
        let invalid = || Error::Invalid("请填写有效的 WebDAV 地址或 smb://主机/共享名".into());
        let url = Url::parse(&self.address).map_err(|_| invalid())?;
        if url.host_str().is_none()
            || !url.username().is_empty()
            || url.password().is_some()
            || url.query().is_some()
            || url.fragment().is_some()
        {
            return Err(invalid());
        }
        match (self.kind, url.scheme()) {
            (WEBDAV, "http" | "https") => {}
            (SMB, "smb") if valid_name(&self.share(&url)?) => {}
            _ => return Err(invalid()),
        }
        Ok(url)
    }
    pub fn share(&self, url: &Url) -> Result<String, Error> {
        percent_encoding::percent_decode_str(url.path().trim_matches('/'))
            .decode_utf8()
            .map(|s| s.into_owned())
            .map_err(|_| Error::Invalid("无效共享名".into()))
    }
    pub fn validate(&mut self, repo: &dyn super::Repository) -> Result<(), Error> {
        self.name = self.name.trim().to_owned();
        self.username = self.username.trim().to_owned();
        self.address = self.address.trim().trim_end_matches('/').to_owned();
        self.directory = folder(&self.directory)?;
        self.url()?;
        if self.name.is_empty() {
            return Err(Error::Invalid("请填写存储名称".into()));
        }
        if let Some(id) = self.id {
            let old = repo.storage(id)?;
            if self.password.is_empty() && !old.password.is_empty() {
                if (self.kind, &self.address, &self.username)
                    != (old.kind, &old.address, &old.username)
                {
                    return Err(Error::Invalid("更改连接地址或账号时请重新输入密码".into()));
                }
                self.password = old.password;
            }
        }
        Ok(())
    }
}

#[derive(Serialize)]
pub struct NasLink {
    pub id: i64,
    pub storage_id: i64,
    pub directory: String,
    pub enabled: bool,
    pub latest: Option<u32>,
    pub pending: u32,
    pub failed: u32,
}

#[derive(Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Selection {
    New,
    Missing,
    Selected,
}

#[derive(Deserialize)]
pub struct SyncChoice {
    pub mode: Selection,
    #[serde(default)]
    pub episodes: Vec<u32>,
}

#[derive(Deserialize)]
pub struct Bind {
    pub storage_id: i64,
    pub directory: String,
    pub enabled: bool,
    #[serde(flatten)]
    pub choice: SyncChoice,
}

#[derive(Serialize)]
pub struct Download {
    pub id: i64,
    pub link_id: i64,
    pub storage_name: String,
    #[serde(skip)]
    pub temp_name: String,
    pub title: String,
    pub episode: u32,
    #[serde(skip)]
    pub fid: String,
    pub name: String,
    pub size: Option<u64>,
    pub state: u8,
    pub transferred: u64,
    pub message: String,
    pub attempts: u32,
    pub retry_at: Option<String>,
    pub storage_id: i64,
    pub directory: String,
}

pub struct Batch {
    pub latest: Option<u32>,
    pub after_episode: u32,
    pub files: BTreeMap<u32, Saved>,
}

pub trait NasRepository {
    fn storages(&self) -> Result<Vec<Storage>, Error>;
    fn storage(&self, id: i64) -> Result<Storage, Error>;
    fn save_storage(&self, input: &Storage) -> Result<i64, Error>;
    fn delete_storage(&self, id: i64) -> Result<(), Error>;
    fn nas_link(&self, id: i64) -> Result<Option<NasLink>, Error>;
    fn unlink_nas(&self, id: i64) -> Result<(), Error>;
    fn enqueue(&self, id: i64, input: &Bind, binding: bool, batch: Batch) -> Result<usize, Error>;
    fn downloads(&self, id: Option<i64>) -> Result<Vec<Download>, Error>;
    fn control(&self, id: i64, action: &str) -> Result<(), Error>;
    fn claim(&self) -> Result<Option<Download>, Error>;
    fn progress(&self, id: i64, done: u64) -> Result<bool, Error>;
    fn finish(&self, job: &Download, result: Result<u64, Error>) -> Result<(), Error>;
}
