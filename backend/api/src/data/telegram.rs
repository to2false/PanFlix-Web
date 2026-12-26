use super::external::{Clients, response};
use crate::biz::{Error, Link, Resource, Results, SearchSource};
use async_trait::async_trait;
use regex::Regex;
use scraper::{Html, Selector};
use std::{collections::HashSet, sync::LazyLock};

static SHARE: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"https?://pan\.quark\.cn/s/([A-Za-z0-9_-]+)(?:\?(?:pwd|passcode)=([A-Za-z0-9]+))?")
        .unwrap()
});
static CODE: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"(?:提取码|密码|访问码)\s*[:：]?\s*([A-Za-z0-9]{4,8})").unwrap());

fn parse(body: &str, channel: &str, resources: &mut Vec<Resource>) -> Result<Option<u64>, Error> {
    let doc = Html::parse_document(body);
    let message = Selector::parse(".tgme_widget_message[data-post]").unwrap();
    let text = Selector::parse(".tgme_widget_message_text").unwrap();
    let anchor = Selector::parse("a[href]").unwrap();
    let time = Selector::parse("time[datetime]").unwrap();
    if doc
        .select(
            &Selector::parse(".tgme_channel_history, .tgme_widget_message, .tgme_channel_info")
                .unwrap(),
        )
        .next()
        .is_none()
    {
        return Err(Error::External("频道不存在或无法公开访问".into()));
    }
    let mut oldest = None;
    for msg in doc.select(&message) {
        if let Some(id) = msg
            .attr("data-post")
            .and_then(|v| v.rsplit_once('/'))
            .and_then(|(_, id)| id.parse::<u64>().ok())
        {
            oldest = Some(oldest.map_or(id, |other: u64| other.min(id)));
        }
        let Some(published_at) = msg
            .select(&time)
            .next()
            .and_then(|t| t.attr("datetime"))
            .and_then(|s| s.parse().ok())
        else {
            continue;
        };
        let Some(node) = msg.select(&text).next() else {
            continue;
        };
        let description = node.text().collect::<Vec<_>>().join("\n");
        let title = description
            .lines()
            .find(|l| !l.trim().is_empty())
            .unwrap_or("")
            .chars()
            .take(80)
            .collect::<String>();
        let code = CODE
            .captures(&description)
            .map(|m| m[1].to_string())
            .unwrap_or_default();
        let links = node
            .select(&anchor)
            .filter_map(|a| a.attr("href"))
            .chain([description.as_str()]);
        for link in links {
            for m in SHARE.captures_iter(link) {
                resources.push(Resource {
                    title: title.clone(),
                    description: description.clone(),
                    channel: channel.into(),
                    published_at,
                    source: "Telegram",
                    drive_type: "夸克",
                    link: Link {
                        share_url: format!("https://pan.quark.cn/s/{}", &m[1]),
                        share_code: m
                            .get(2)
                            .map_or_else(|| code.clone(), |v| v.as_str().to_owned()),
                    },
                });
            }
        }
    }
    Ok(oldest)
}

#[async_trait]
impl SearchSource for Clients {
    async fn search(&self, keyword: &str) -> Result<Results, Error> {
        if !self.settings.telegram {
            return Err(Error::External("Telegram 搜索已关闭".into()));
        }
        if self.settings.channels.is_empty() {
            return Err(Error::External("尚未配置 Telegram 频道".into()));
        }
        let mut out = Results::default();
        let mut succeeded = false;
        for channel in &self.settings.channels {
            let mut before = None;
            loop {
                let mut request = self
                    .telegram
                    .get(format!("{}/{channel}", self.telegram_url));
                if !keyword.is_empty() {
                    request = request.query(&[("q", keyword)]);
                }
                if let Some(id) = before {
                    request = request.query(&[("before", id)]);
                }
                let page = async {
                    let html = response(request, "Telegram")
                        .await?
                        .text()
                        .await
                        .map_err(|_| Error::External("频道读取失败".into()))?;
                    parse(&html, channel, &mut out.resources)
                }
                .await;
                match page {
                    Err(e) => {
                        out.warnings.push(format!("@{channel} · {e}"));
                        break;
                    }
                    Ok(next) => {
                        succeeded = true;
                        if keyword.is_empty()
                            || next.is_none()
                            || before.is_some() && next >= before
                        {
                            break;
                        }
                        before = next;
                    }
                }
            }
        }
        if !succeeded {
            return Err(Error::External(out.warnings.join("；")));
        }
        out.resources
            .sort_by_key(|r| std::cmp::Reverse(r.published_at));
        let mut seen = HashSet::new();
        out.resources
            .retain(|r| seen.insert(r.link.share_url.clone()));
        Ok(out)
    }
}
