use super::external::{Clients, response};
use crate::biz::{Error, Link, Resource, Results, SearchSource};
use async_trait::async_trait;
use regex::Regex;
use scraper::{ElementRef, Html, Node, Selector};
use std::{collections::HashSet, sync::LazyLock};

static SHARE: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"https?://pan\.quark\.cn/s/([A-Za-z0-9_-]+)(?:\?(?:pwd|passcode)=([A-Za-z0-9]+))?")
        .unwrap()
});
static CODE: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"(?:提取码|密码|访问码)\s*[:：]?\s*([A-Za-z0-9]{4,8})").unwrap());

static TITLE_PREFIX: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"^(?:资源)?(?:名称|标题)\s*[:：]\s*").unwrap());

fn message_text(node: ElementRef<'_>) -> String {
    // Telegram wraps individual search hits in inline elements. Only <br> breaks a line.
    let mut text = String::new();
    for child in node.descendants() {
        match child.value() {
            Node::Text(t) => text.push_str(t),
            Node::Element(el) if el.name() == "br" => text.push('\n'),
            _ => {}
        }
    }
    TITLE_PREFIX.replace(text.trim(), "").into_owned()
}

fn normalized(text: &str) -> String {
    text.chars()
        .filter(|c| !c.is_whitespace())
        .flat_map(char::to_lowercase)
        .collect()
}

fn parse(
    body: &str,
    channel: &str,
    keyword: &str,
    resources: &mut Vec<Resource>,
) -> Result<Option<u64>, Error> {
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
        let description = message_text(node);
        if !keyword.is_empty()
            && !description
                .lines()
                .any(|line| normalized(line).contains(keyword))
        {
            continue;
        }
        let title = description
            .lines()
            .next()
            .unwrap_or("")
            .trim()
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
        self.telegram_results(keyword, None, None, true).await
    }
    async fn search_page(
        &self,
        keyword: &str,
        channel: Option<&str>,
        before: Option<u64>,
    ) -> Result<Results, Error> {
        if before.is_some() && channel.is_none() {
            return Err(Error::Invalid("翻页需指定频道".into()));
        }
        self.telegram_results(keyword, channel, before, false).await
    }
}

impl Clients {
    async fn telegram_results(
        &self,
        keyword: &str,
        selected: Option<&str>,
        cursor: Option<u64>,
        all_pages: bool,
    ) -> Result<Results, Error> {
        if !self.settings.telegram {
            return Err(Error::External("Telegram 搜索已关闭".into()));
        }
        if self.settings.channels.is_empty() {
            return Err(Error::External("尚未配置 Telegram 频道".into()));
        }
        if !self.settings.channels.iter().any(|c| c.enabled) {
            return Err(Error::External("尚未启用任何 Telegram 频道".into()));
        }
        if selected.is_some_and(|id| {
            !self
                .settings
                .channels
                .iter()
                .any(|c| c.enabled && c.id == id)
        }) {
            return Err(Error::Invalid("频道未配置或已停用".into()));
        }
        let mut tasks = tokio::task::JoinSet::new();
        let mut completed = Vec::new();
        for (index, config) in self.settings.channels.iter().enumerate() {
            if !config.enabled || selected.is_some_and(|id| id != config.id) {
                continue;
            }
            let search = search_channel(
                self.telegram.clone(),
                format!("{}/{}", self.telegram_url, config.id),
                config.id.clone(),
                keyword.to_owned(),
                cursor,
                all_pages,
            );
            if keyword.is_empty() || selected.is_some() {
                completed.push((index, search.await));
            } else {
                tasks.spawn(async move { (index, search.await) });
            }
        }
        while let Some(result) = tasks.join_next().await {
            completed.push(result.map_err(|_| Error::External("Telegram 搜索任务异常".into()))?);
        }

        // Keep the original tie-breaker for equal timestamps and duplicate links.
        completed.sort_unstable_by_key(|(index, _)| *index);
        let mut out = Results::default();
        let mut succeeded = false;
        for (_, (ok, result)) in completed {
            succeeded |= ok;
            out.resources.extend(result.resources);
            out.warnings.extend(result.warnings);
            out.next.extend(result.next);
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

async fn search_channel(
    client: reqwest::Client,
    url: String,
    channel: String,
    keyword: String,
    cursor: Option<u64>,
    all_pages: bool,
) -> (bool, Results) {
    let needle = normalized(&keyword);
    let mut out = Results::default();
    let mut succeeded = false;
    let mut before = cursor;
    loop {
        let mut request = client.get(&url);
        if !keyword.is_empty() {
            request = request.query(&[("q", &keyword)]);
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
            parse(&html, &channel, &needle, &mut out.resources)
        }
        .await;
        match page {
            Err(e) => {
                out.warnings.push(format!("@{channel} · {e}"));
                break;
            }
            Ok(next) => {
                succeeded = true;
                let Some(id) = next else { break };
                if keyword.is_empty() || before.is_some_and(|prev| id >= prev) {
                    break;
                }
                if !all_pages {
                    out.next.insert(channel, id);
                    break;
                }
                before = Some(id);
            }
        }
    }
    (succeeded, out)
}
