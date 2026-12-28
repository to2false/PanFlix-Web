use super::{Listing, Meter, Ordering};
use crate::biz::{
    Error, FileStream,
    nas::{Storage, valid_name},
};
use futures_util::TryStreamExt;
use smb::{
    Client, ClientConfig, ConnectionConfig, CreateDisposition, CreateOptions, Directory,
    FileAccessMask, FileCreateArgs, FileDirectoryInformation, FileRenameInformation,
    FileStandardInformation, Resource, UncPath,
};
use std::{sync::Arc, time::Duration};

pub struct Share {
    client: Client,
    root: UncPath,
}
fn read_error(_: smb::Error) -> Error {
    Error::External("无法读取 SMB 目录，请检查路径和权限".into())
}
fn write_error<E>(_: E) -> Error {
    Error::External("SMB 写入失败，请检查连接、权限或剩余空间".into())
}
fn relative(path: &str) -> String {
    path.trim_matches('/').replace('/', "\\")
}
impl Share {
    pub async fn open(storage: &Storage) -> Result<Self, Error> {
        let url = storage.url()?;
        let root = format!(r"\\{}\{}", url.host_str().unwrap(), storage.share(&url)?)
            .parse::<UncPath>()
            .map_err(|_| Error::Invalid("SMB 共享路径无效".into()))?;
        let config = ClientConfig {
            dfs: false,
            connection: ConnectionConfig {
                port: url.port(),
                timeout: Some(Duration::from_secs(30)),
                ..Default::default()
            },
            ..Default::default()
        };
        let client = Client::new(config);
        client
            .share_connect(&root, &storage.username, storage.password.clone())
            .await
            .map_err(|_| Error::External("SMB 连接失败，请检查主机、端口、共享名和账号".into()))?;
        Ok(Self { client, root })
    }
    pub async fn close(&self) {
        let _ = self.client.close().await;
    }
    pub async fn list(&self, path: &str) -> Result<Listing, Error> {
        let p = self.root.clone().with_path(&relative(path));
        let Resource::Directory(dir) = self
            .client
            .create_file(&p, &FileCreateArgs::make_list_dir())
            .await
            .map_err(read_error)?
        else {
            return Err(Error::Invalid("SMB 路径不是目录".into()));
        };
        let dir = Arc::new(dir);
        let mut entries = Directory::query::<FileDirectoryInformation>(&dir, "*")
            .await
            .map_err(read_error)?;
        let mut files = Listing::new();
        while let Some(info) = entries.try_next().await.map_err(read_error)? {
            let name = info.file_name.to_string();
            if valid_name(&name) {
                files.insert(
                    name,
                    (!info.file_attributes.directory()).then_some(info.end_of_file),
                );
            }
        }
        drop(entries);
        dir.close().await.map_err(read_error)?;
        Ok(files)
    }
    pub async fn write(
        &self,
        tmp: &str,
        dest: &str,
        mut source: FileStream,
        size: u64,
        meter: &Meter,
    ) -> Result<(), Error> {
        let args = FileCreateArgs::make_open_existing(
            FileAccessMask::new()
                .with_generic_write(true)
                .with_file_read_attributes(true)
                .with_delete(true),
        )
        .with_disposition(CreateDisposition::OverwriteIf)
        .with_options(CreateOptions::new().with_non_directory_file(true));
        let path = self.root.clone().with_path(&relative(tmp));
        let Resource::File(file) = self
            .client
            .create_file(&path, &args)
            .await
            .map_err(write_error)?
        else {
            return Err(Error::Invalid("SMB 临时文件不可写".into()));
        };
        let mut done = 0;
        while let Some(chunk) = source.try_next().await? {
            let mut buf = &chunk[..];
            while !buf.is_empty() {
                let n = file
                    .write_block(&buf[..buf.len().min(65536)], done, None)
                    .await
                    .map_err(write_error)?;
                if n == 0 {
                    return Err(Error::External("SMB 写入中断".into()));
                }
                done += n as u64;
                meter.store(done, Ordering::Relaxed);
                buf = &buf[n..];
            }
        }
        file.flush().await.map_err(write_error)?;
        let info = file
            .query_info::<FileStandardInformation>()
            .await
            .map_err(write_error)?;
        if done != size || info.end_of_file != size {
            return Err(Error::External("SMB 临时文件大小校验失败".into()));
        }
        file.set_info(FileRenameInformation {
            replace_if_exists: false.into(),
            root_directory: 0,
            file_name: relative(dest).as_str().into(),
        })
        .await
        .map_err(|_| Error::External("SMB 改名失败，请检查同名冲突及权限".into()))?;
        file.close().await.map_err(write_error)?;
        Ok(())
    }
}
