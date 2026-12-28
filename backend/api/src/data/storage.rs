mod dav;
mod share;
use crate::biz::{
    DownloadSource, Error,
    nas::{Download, Storage, WEBDAV, valid_name},
};
use std::{
    collections::BTreeMap,
    sync::{
        Arc,
        atomic::{AtomicU64, Ordering},
    },
};

pub type Meter = Arc<AtomicU64>;
pub type Listing = BTreeMap<String, Option<u64>>;

pub enum Target {
    Dav(dav::Dav),
    Smb(Box<share::Share>),
}
impl Target {
    pub async fn connect(storage: &Storage) -> Result<Self, Error> {
        if storage.kind == WEBDAV {
            Ok(Self::Dav(dav::Dav::new(storage)?))
        } else {
            Ok(Self::Smb(Box::new(share::Share::open(storage).await?)))
        }
    }
    pub async fn list(&self, path: &str) -> Result<Listing, Error> {
        match self {
            Self::Dav(d) => d.list(path).await,
            Self::Smb(d) => d.list(path).await,
        }
    }
    pub async fn close(&self) {
        if let Self::Smb(s) = self {
            s.close().await;
        }
    }
    pub async fn copy(
        &self,
        download: impl Future<Output = Result<DownloadSource, Error>>,
        job: &Download,
        meter: Meter,
    ) -> Result<u64, Error> {
        if !valid_name(&job.name) {
            return Err(Error::Invalid("无效的文件名".into()));
        }
        let files = self.list(&job.directory).await?;
        if let Some(existing) = files.get(&job.name) {
            if let Some(size) = existing
                && Some(*size) == job.size
            {
                return Ok(*size);
            }
            return Err(Error::Invalid(
                "目标同名文件大小不同或无法校验，已保留原文件".into(),
            ));
        }
        let source = download.await?;
        let length = source.size;
        if job.size.is_some() && length.is_some() && job.size != length {
            return Err(Error::Invalid("夸克文件大小已变化，请重新选择文件".into()));
        }
        let size = job
            .size
            .or(length)
            .filter(|n| *n > 0)
            .ok_or_else(|| Error::Invalid("无法校验夸克文件大小".into()))?;
        let tmp = format!("{}{}", job.directory, job.temp_name);
        let final_path = format!("{}{}", job.directory, job.name);
        match self {
            Self::Dav(d) => {
                d.write(&tmp, &final_path, source.stream, size, meter.clone())
                    .await?
            }
            Self::Smb(s) => {
                s.write(&tmp, &final_path, source.stream, size, &meter)
                    .await?
            }
        }
        Ok(meter.load(Ordering::Relaxed))
    }
}
