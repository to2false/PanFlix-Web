use super::external::{Clients, response};
use crate::biz::{Directory, Drive, Error, File, FilePage, Link, Shared, TransferOutcome};
use async_trait::async_trait;
use reqwest::{Method, RequestBuilder};
use serde::Deserialize;
use serde_json::{Value, json};
use std::{num::NonZeroU32, time::Duration};

#[derive(Deserialize)]
struct Reply {
    code: i64,
    data: Option<Value>,
    metadata: Option<Value>,
}

const PAGE_SIZE: u64 = 50;

impl Clients {
    fn quark(&self, method: Method, path: &str) -> RequestBuilder {
        self.http
            .request(method, format!("{}/{path}", self.quark_url))
            .query(&[("pr", "ucpro"), ("fr", "pc"), ("uc_param_str", "")])
            .header("Referer", "https://pan.quark.cn/")
            .header("Origin", "https://pan.quark.cn")
            .header("Cookie", &self.settings.cookie)
    }
    async fn reply(&self, req: RequestBuilder, stage: &str) -> Result<Reply, Error> {
        if self.settings.cookie.is_empty() {
            return Err(Error::External("尚未配置夸克 Cookie".into()));
        }
        let result: Reply = response(req, stage)
            .await?
            .json()
            .await
            .map_err(|_| Error::External(format!("{stage} · 夸克响应异常")))?;
        match result.code {
            401 | 403 | 31001 => Err(Error::External("夸克凭据失效或无权限".into())),
            _ => Ok(result),
        }
    }
    async fn call(&self, req: RequestBuilder, stage: &str) -> Result<Reply, Error> {
        let result = self.reply(req, stage).await?;
        match result.code {
            0 => Ok(result),
            code => Err(Error::External(format!("{stage} · 夸克错误码 {code}"))),
        }
    }
    async fn file_page(
        &self,
        folder: &str,
        share: Option<(&str, &str)>,
        index: u32,
        offset: u64,
    ) -> Result<FilePage, Error> {
        #[derive(Deserialize)]
        struct Page {
            list: Vec<File>,
        }
        let (path, stage) = if share.is_some() {
            ("share/sharepage/detail", "读取夸克分享失败")
        } else {
            ("file/sort", "读取夸克目录失败")
        };
        let mut req = self
            .quark(Method::GET, path)
            .query(&[
                ("pdir_fid", folder),
                ("_size", &PAGE_SIZE.to_string()),
                ("_fetch_total", "1"),
                ("_sort", "file_type:asc,updated_at:desc"),
                ("_fetch_sub_dirs", "0"),
            ])
            .query(&[("_page", index)]);
        if let Some((id, token)) = share {
            req = req.query(&[
                ("pwd_id", id),
                ("stoken", token),
                ("force", "0"),
                ("_fetch_banner", "0"),
            ]);
        }
        let reply = self.call(req, stage).await?;
        let total = reply.metadata.and_then(|v| v["_total"].as_u64());
        let page: Page = serde_json::from_value(reply.data.unwrap_or_default())
            .map_err(|_| Error::External(format!("{stage} · 缺少文件列表")))?;
        let count = page.list.len();
        let has_more = total.map_or(count as u64 >= PAGE_SIZE, |n| offset + (count as u64) < n);
        if has_more && count == 0 {
            return Err(Error::External(format!("{stage} · 分页不完整")));
        }
        Ok(FilePage {
            files: page.list,
            has_more,
        })
    }

    async fn list_files(
        &self,
        folder: &str,
        share: Option<(&str, &str)>,
    ) -> Result<Vec<File>, Error> {
        let mut files = Vec::new();
        for index in 1u32.. {
            let page = self
                .file_page(folder, share, index, files.len() as u64)
                .await?;
            files.extend(page.files);
            if !page.has_more {
                break;
            }
        }
        Ok(files)
    }
}

#[async_trait]
impl Drive for Clients {
    async fn directory(&self, path: &str) -> Result<Directory, Error> {
        if !path.starts_with('/') {
            return Err(Error::Invalid("夸克目录需以 / 开头".into()));
        }
        let mut fid = "0".to_string();
        for name in path.split('/').filter(|p| !p.is_empty()) {
            fid = self
                .list_files(&fid, None)
                .await?
                .into_iter()
                .find(|f| f.dir && f.name == name)
                .ok_or_else(|| Error::External(format!("夸克目录不存在 · {name}")))?
                .fid;
        }
        let files = self.list_files(&fid, None).await?;
        Ok(Directory { fid, files })
    }
    async fn open_share(&self, link: &Link) -> Result<Shared, Error> {
        let id = link
            .share_url
            .strip_prefix("https://pan.quark.cn/s/")
            .filter(|id| {
                !id.is_empty()
                    && id
                        .bytes()
                        .all(|b| b.is_ascii_alphanumeric() || b == b'_' || b == b'-')
            })
            .ok_or_else(|| Error::Invalid("无效的夸克分享链接".into()))?;
        let req = self
            .quark(Method::POST, "share/sharepage/token")
            .json(&json!({"pwd_id":id,"passcode":link.share_code}));
        let token = self
            .call(req, "分享失效或提取码错误")
            .await?
            .data
            .and_then(|v| v["stoken"].as_str().map(str::to_owned))
            .filter(|s| !s.is_empty())
            .ok_or_else(|| Error::External("夸克分享缺少访问令牌".into()))?;
        Ok(Shared {
            id: id.into(),
            token,
            files: vec![],
        })
    }
    async fn share_page(
        &self,
        share: &Shared,
        folder: &str,
        page: NonZeroU32,
    ) -> Result<FilePage, Error> {
        self.file_page(
            folder,
            Some((&share.id, &share.token)),
            page.get(),
            u64::from(page.get() - 1) * PAGE_SIZE,
        )
        .await
    }
    async fn resolve(&self, link: &Link) -> Result<Shared, Error> {
        let mut share = self.open_share(link).await?;
        let mut folders = std::collections::VecDeque::from([("0".to_string(), "/".to_string())]);
        while let Some((fid, path)) = folders.pop_front() {
            for mut file in self
                .list_files(&fid, Some((&share.id, &share.token)))
                .await?
            {
                if file.dir {
                    folders.push_back((file.fid, format!("{path}{}/", file.name)));
                } else {
                    file.path = path.clone();
                    share.files.push(file)
                }
            }
        }
        Ok(share)
    }
    async fn transfer(
        &self,
        share: &Shared,
        files: &[&File],
        dest: &str,
    ) -> Result<Vec<TransferOutcome>, Error> {
        let req=self.quark(Method::POST,"share/sharepage/save").query(&[("app","clouddrive")])
            .json(&json!({
                "fid_list":files.iter().map(|f|&f.fid).collect::<Vec<_>>(),
                "fid_token_list":files.iter().map(|f|&f.share_fid_token).collect::<Vec<_>>(),
                "pwd_id":share.id,"stoken":share.token,"to_pdir_fid":dest,"pdir_fid":"0","scene":"link"
            }));
        #[derive(Deserialize)]
        struct Ticket {
            task_id: String,
        }
        #[derive(Deserialize)]
        struct State {
            status: i64,
            save_as: Option<Saved>,
        }
        #[derive(Deserialize)]
        struct Saved {
            save_as_top_fids: Vec<String>,
        }
        let reply = self.reply(req, "发起转存失败").await?;
        if reply.code != 0 {
            return Err(Error::TransferRejected(format!(
                "发起转存失败 · 夸克错误码 {}",
                reply.code
            )));
        }
        let ticket: Ticket = serde_json::from_value(reply.data.unwrap_or_default())
            .map_err(|_| Error::External("夸克未返回转存任务".into()))?;
        for retry in 0..60 {
            let req = self
                .quark(Method::GET, "task")
                .query(&[("task_id", &ticket.task_id)])
                .query(&[("retry_index", retry)]);
            let state: State = serde_json::from_value(
                self.call(req, "查询转存任务失败")
                    .await?
                    .data
                    .unwrap_or_default(),
            )
            .map_err(|_| Error::External("夸克转存任务状态异常".into()))?;
            match state.status {
                0 | 1 => tokio::time::sleep(Duration::from_millis(500)).await,
                2 => {
                    let ids = state
                        .save_as
                        .ok_or_else(|| Error::External("转存结果未返回文件 ID".into()))?
                        .save_as_top_fids;
                    if files.len() == 1 && ids.len() == 1 && !ids[0].is_empty() {
                        return Ok(vec![TransferOutcome::Saved(ids[0].clone())]);
                    }
                    if ids.is_empty() {
                        return Ok(files.iter().map(|_| TransferOutcome::NotSaved).collect());
                    }
                    // The task can partially succeed. Only rename a returned ID with the expected name.
                    let mut actual = self.list_files(dest, None).await?;
                    actual.retain(|f| ids.contains(&f.fid));
                    let matched: Vec<_> = files
                        .iter()
                        .map(|f| {
                            actual
                                .iter()
                                .position(|a| a.name == f.name)
                                .map(|i| actual.swap_remove(i).fid)
                        })
                        .collect();
                    // Only retry missing files if every returned ID was accounted for.
                    let accounted = matched.iter().flatten().count() == ids.len();
                    return Ok(matched
                        .into_iter()
                        .map(|id| match id {
                            Some(id) => TransferOutcome::Saved(id),
                            None if accounted => TransferOutcome::NotSaved,
                            None => TransferOutcome::Unconfirmed,
                        })
                        .collect());
                }
                code => {
                    return Err(Error::TransferRejected(format!(
                        "夸克转存任务失败 · 状态 {code}"
                    )));
                }
            }
        }
        Err(Error::External(
            "夸克转存结果超时，下一次检查将重新读取目录".into(),
        ))
    }
    async fn rename(&self, fid: &str, name: &str) -> Result<(), Error> {
        self.call(
            self.quark(Method::POST, "file/rename")
                .json(&json!({"fid":fid,"file_name":name})),
            "夸克重命名失败",
        )
        .await?;
        Ok(())
    }
}
