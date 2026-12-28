use super::{Listing, Meter, Ordering};
use crate::biz::{
    Error, FileStream,
    nas::{Storage, valid_name},
};
use futures_util::TryStreamExt;
use reqwest::{Client, Method, RequestBuilder, Response, StatusCode, Url};
use std::time::Duration;

pub struct Dav {
    client: Client,
    base: Url,
    user: String,
    password: String,
}
fn failed(_: reqwest::Error) -> Error {
    Error::External("WebDAV 连接或传输失败，请检查地址、证书和网络".into())
}

impl Dav {
    pub fn new(storage: &Storage) -> Result<Self, Error> {
        Ok(Self {
            client: Client::builder()
                .connect_timeout(Duration::from_secs(15))
                .redirect(reqwest::redirect::Policy::none())
                .build()
                .map_err(failed)?,
            base: storage.url()?,
            user: storage.username.clone(),
            password: storage.password.clone(),
        })
    }
    fn url(&self, path: &str) -> Url {
        let mut url = self.base.clone();
        url.path_segments_mut()
            .unwrap()
            .pop_if_empty()
            .extend(path.trim_start_matches('/').split('/'));
        url
    }
    fn request(&self, method: Method, path: &str) -> RequestBuilder {
        let mut req = self.client.request(method, self.url(path));
        if !self.user.is_empty() {
            req = req.basic_auth(&self.user, Some(&self.password));
        }
        req
    }
    async fn send(req: RequestBuilder) -> Result<Response, Error> {
        let res = req.send().await.map_err(failed)?;
        match res.status() {
            StatusCode::UNAUTHORIZED | StatusCode::FORBIDDEN => {
                Err(Error::Invalid("WebDAV 账号无效或目录权限不足".into()))
            }
            StatusCode::PRECONDITION_FAILED => {
                Err(Error::Invalid("NAS 同名文件冲突，已保留原文件".into()))
            }
            status if status.is_success() => Ok(res),
            status => Err(Error::External(format!("WebDAV 请求失败 · HTTP {status}"))),
        }
    }
    pub async fn list(&self, path: &str) -> Result<Listing, Error> {
        let req = self.request(Method::from_bytes(b"PROPFIND").unwrap(), path)
            .header("Depth", "1")
            .header("Content-Type", "application/xml")
            .body(r#"<propfind xmlns="DAV:"><prop><resourcetype/><getcontentlength/></prop></propfind>"#)
            .timeout(Duration::from_secs(30));
        let xml = Self::send(req).await?.text().await.map_err(failed)?;
        let doc = roxmltree::Document::parse(&xml)
            .map_err(|_| Error::External("无法解析 WebDAV 目录".into()))?;
        let mut found = false;
        let mut files = Listing::new();
        let base = self.url(path);
        for node in doc.descendants().filter(|n| n.has_tag_name("response")) {
            let Some(href) = node
                .children()
                .find(|n| n.has_tag_name("href"))
                .and_then(|n| n.text())
            else {
                continue;
            };
            let Ok(url) = base.join(href) else { continue };
            let dir = node.descendants().any(|n| n.has_tag_name("collection"));
            if url.path().trim_end_matches('/') == base.path().trim_end_matches('/') {
                found = dir;
                continue;
            }
            let Some(raw) = url.path().trim_end_matches('/').rsplit('/').next() else {
                continue;
            };
            let Ok(name) = percent_encoding::percent_decode_str(raw).decode_utf8() else {
                continue;
            };
            if !valid_name(&name) {
                continue;
            }
            let size = if dir {
                None
            } else {
                Some(
                    node.descendants()
                        .find(|n| n.has_tag_name("getcontentlength"))
                        .and_then(|n| n.text())
                        .and_then(|s| s.parse().ok())
                        .unwrap_or(0),
                )
            };
            files.insert(name.into_owned(), size);
        }
        if !found {
            return Err(Error::External(
                "WebDAV 未返回目标目录，请检查路径和权限".into(),
            ));
        }
        Ok(files)
    }
    pub async fn write(
        &self,
        tmp: &str,
        dest: &str,
        source: FileStream,
        size: u64,
        meter: Meter,
    ) -> Result<(), Error> {
        let progress = meter.clone();
        let stream = source.inspect_ok(move |chunk| {
            progress.fetch_add(chunk.len() as u64, Ordering::Relaxed);
        });
        let put = self
            .request(Method::PUT, tmp)
            .header("Content-Length", size)
            .body(reqwest::Body::wrap_stream(stream));
        Self::send(put).await?;
        let saved = Self::send(
            self.request(Method::HEAD, tmp)
                .timeout(Duration::from_secs(30)),
        )
        .await?;
        let length = saved
            .headers()
            .get("Content-Length")
            .and_then(|v| v.to_str().ok())
            .and_then(|s| s.parse::<u64>().ok());
        if length != Some(size) || meter.load(Ordering::Relaxed) != size {
            return Err(Error::External("WebDAV 临时文件大小校验失败".into()));
        }
        let mv = self
            .request(Method::from_bytes(b"MOVE").unwrap(), tmp)
            .header("Destination", self.url(dest).as_str())
            .header("Overwrite", "F")
            .timeout(Duration::from_secs(30));
        Self::send(mv).await?;
        Ok(())
    }
}
