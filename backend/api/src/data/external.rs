use crate::biz::*;
use async_trait::async_trait;
use reqwest::{Client, RequestBuilder, redirect::Policy};
use serde::{Deserialize, de::DeserializeOwned};
use std::{num::NonZeroU32, sync::Arc, time::Duration};

pub struct Clients {
    pub(super) tmdb_url: String,
    pub(super) telegram_url: String,
    pub(super) quark_url: String,
    pub(super) quark_download_url: String,
    pub(super) settings: Settings,
    pub(super) http: Client,
    pub(super) telegram: Client,
}

impl Remote for Clients {}

impl Clients {
    pub fn connect(settings: Settings) -> Result<Arc<dyn Remote>, Error> {
        Ok(Arc::new(Self::new(settings)?))
    }
    fn new(settings: Settings) -> Result<Self, Error> {
        let builder = || {
            Client::builder().timeout(Duration::from_secs(25)).redirect(Policy::none())
            .user_agent("Mozilla/5.0 (Windows NT 10.0; Win64; x64) AppleWebKit/537.36 Chrome/120.0.0.0 Safari/537.36")
        };
        let mut telegram = builder();
        if !settings.proxy.is_empty() {
            telegram = telegram.proxy(
                reqwest::Proxy::all(&settings.proxy)
                    .map_err(|_| Error::Invalid("代理地址无效".into()))?,
            );
        }
        let failure = |_| Error::External("HTTP 客户端初始化失败".into());
        Ok(Self {
            tmdb_url: if settings.tmdb.is_empty() {
                "https://www.themoviedb.org"
            } else {
                "https://api.themoviedb.org/3"
            }
            .into(),
            telegram_url: "https://t.me/s".into(),
            quark_url: "https://drive-pc.quark.cn/1/clouddrive".into(),
            quark_download_url: "https://drive.quark.cn/1/clouddrive/file/download".into(),
            settings,
            http: builder().build().map_err(failure)?,
            telegram: telegram.build().map_err(failure)?,
        })
    }

    async fn tmdb<T: DeserializeOwned>(
        &self,
        path: &str,
        query: &[(&str, &str)],
    ) -> Result<T, Error> {
        let token = &self.settings.tmdb;
        let request = self
            .http
            .get(format!("{}/{path}", self.tmdb_url))
            .query(&[("language", "zh-CN")])
            .query(query);
        let request = if token.contains('.') {
            request.bearer_auth(token)
        } else {
            request.query(&[("api_key", token)])
        };
        response(request, "TMDB")
            .await?
            .json()
            .await
            .map_err(|_| Error::External("TMDB 分集或剧集数据格式异常".into()))
    }
}

// Never propagate a reqwest error containing a request URL, token or proxy credentials.
pub(super) async fn response(
    request: RequestBuilder,
    service: &str,
) -> Result<reqwest::Response, Error> {
    let res = request
        .send()
        .await
        .map_err(|_| Error::External(format!("{service} 请求失败，请检查网络和配置")))?;
    match res.status().as_u16() {
        200..=299 => Ok(res),
        401 | 403 => Err(Error::External(format!("{service} 凭据失效或无访问权限"))),
        status => Err(Error::External(format!(
            "{service} 请求失败 · HTTP {status}"
        ))),
    }
}
#[async_trait]
impl Metadata for Clients {
    async fn shows(&self, keyword: &str) -> Result<Vec<Show>, Error> {
        if self.settings.tmdb.is_empty() {
            return self.web_shows(keyword).await;
        }
        #[derive(Deserialize)]
        struct Response {
            results: Vec<Show>,
        }
        Ok(self
            .tmdb::<Response>("search/tv", &[("query", keyword)])
            .await?
            .results)
    }
    async fn series(&self, id: NonZeroU32) -> Result<Series, Error> {
        if self.settings.tmdb.is_empty() {
            return self.web_series(id).await;
        }
        self.tmdb(&format!("tv/{id}"), &[]).await
    }
    async fn season(&self, id: NonZeroU32, number: u16) -> Result<Season, Error> {
        #[derive(Deserialize)]
        struct Detail {
            episodes: Vec<Episode>,
        }
        let mut episodes = if self.settings.tmdb.is_empty() {
            self.web_episodes(id, number).await?
        } else {
            self.tmdb::<Detail>(&format!("tv/{id}/season/{number}"), &[])
                .await?
                .episodes
        };
        episodes.sort_by_key(|e| e.number);
        let ended = if number == 0 {
            false
        } else if episodes
            .last()
            .is_some_and(|e| e.episode_type.as_deref() == Some("finale"))
        {
            true
        } else {
            let series = self.series(id).await?;
            let today = chrono::Utc::now().with_timezone(&beijing()).date_naive();
            matches!(series.status.as_str(), "Ended" | "Canceled")
                || series.seasons.iter().any(|s| {
                    s.season_number > number && s.air_date.is_some_and(|date| date <= today)
                })
        };
        Ok(Season { episodes, ended })
    }
}

#[cfg(test)]
#[path = "sync_test.rs"]
mod sync_test;
