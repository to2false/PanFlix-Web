use super::Clients;
use crate::biz::{Episode, Error, SeasonInfo, Series, Show};
use chrono::NaiveDate;
use regex::Regex;
use scraper::{ElementRef, Html, Selector};
use std::{num::NonZeroU32, sync::LazyLock};

fn invalid_page() -> Error {
    Error::External("无法识别 TMDB 网页数据，请重试或在设置中填写 TMDB API 凭据".into())
}

fn select(css: &str) -> Selector {
    Selector::parse(css).unwrap()
}

fn text(node: ElementRef<'_>) -> String {
    node.text().collect::<String>().trim().to_owned()
}

fn date(value: &str) -> Option<NaiveDate> {
    static DATE: LazyLock<Regex> =
        LazyLock::new(|| Regex::new(r"(\d{4})\s*年\s*(\d{1,2})\s*月\s*(\d{1,2})\s*日").unwrap());
    let parts = DATE.captures(value)?;
    NaiveDate::from_ymd_opt(
        parts[1].parse().ok()?,
        parts[2].parse().ok()?,
        parts[3].parse().ok()?,
    )
}

impl Clients {
    async fn web_page(&self, path: &str, query: &[(&str, &str)]) -> Result<String, Error> {
        let get = |path: &str| {
            self.http
                .get(format!("{}{path}", self.tmdb_url))
                .header("User-Agent", "PanFlix/0.1")
        };
        let failed = |_| Error::External("TMDB 公开网页请求失败，请检查网络或配置官方 API".into());
        let mut res = get(path)
            .query(&[("language", "zh-CN")])
            .query(query)
            .send()
            .await
            .map_err(failed)?;
        // Numeric TV links redirect once to the title's canonical slug.
        if res.status().is_redirection() {
            let location = res
                .headers()
                .get("location")
                .and_then(|v| v.to_str().ok())
                .filter(|v| v.starts_with("/tv/"))
                .ok_or_else(invalid_page)?;
            res = get(location).send().await.map_err(failed)?;
        }
        if !res.status().is_success() {
            return Err(Error::External(format!(
                "TMDB 公开网页返回 HTTP {}，请重试或配置官方 API",
                res.status().as_u16()
            )));
        }
        res.text().await.map_err(failed)
    }

    pub(super) async fn web_shows(&self, keyword: &str) -> Result<Vec<Show>, Error> {
        let page = self.web_page("/search/tv", &[("query", keyword)]).await?;
        let doc = Html::parse_document(&page);
        let results = doc
            .select(&select("#tv_results"))
            .next()
            .ok_or_else(invalid_page)?;
        let mut shows = Vec::new();
        let titles = select("h2 > span");
        for card in results.select(&select(".media-card-list > [data-object-id]")) {
            let link = card
                .select(&select("a[data-media-type=tv]"))
                .next()
                .ok_or_else(invalid_page)?;
            let id = link
                .attr("href")
                .and_then(|s| s.strip_prefix("/tv/"))
                .and_then(|s| s.split(['-', '?']).next()?.parse().ok())
                .ok_or_else(invalid_page)?;
            let mut names = card.select(&titles).map(text);
            let name = names
                .next()
                .filter(|s| !s.is_empty())
                .ok_or_else(invalid_page)?;
            let original_name = names.next().unwrap_or_default();
            let first_air_date = card
                .select(&select(".release_date"))
                .next()
                .and_then(|n| date(&text(n)))
                .map(|d| d.to_string());
            let poster_path = card
                .select(&select("img.poster"))
                .next()
                .and_then(|n| n.attr("src"))
                .and_then(|s| s.rsplit_once('/'))
                .map(|(_, file)| format!("/{file}"));
            let overview = card
                .select(&select("p"))
                .next()
                .map(text)
                .unwrap_or_default();
            shows.push(Show {
                id,
                name,
                original_name: original_name
                    .strip_prefix('(')
                    .and_then(|s| s.strip_suffix(')'))
                    .unwrap_or(&original_name)
                    .to_owned(),
                first_air_date,
                poster_path,
                overview,
            });
        }
        if shows.is_empty() && !results.text().any(|t| t.contains("找不到和您的查询相符"))
        {
            return Err(invalid_page());
        }
        Ok(shows)
    }

    pub(super) async fn web_series(&self, id: NonZeroU32) -> Result<Series, Error> {
        let page = self.web_page(&format!("/tv/{id}/seasons"), &[]).await?;
        let (seasons, title_path) = seasons(&page)?;
        let title = self.web_page(&title_path, &[]).await?;
        let doc = Html::parse_document(&title);
        let status = doc
            .select(&select(".facts p"))
            .map(text)
            .find(|s| s.starts_with("状态"))
            .ok_or_else(invalid_page)?;
        let status = match status.trim_start_matches("状态").trim() {
            "已完结" => "Ended",
            "已取消" => "Canceled",
            "回归剧" => "Returning Series",
            other => other,
        }
        .to_owned();
        Ok(Series { seasons, status })
    }

    pub(super) async fn web_episodes(
        &self,
        id: NonZeroU32,
        number: u16,
    ) -> Result<Vec<Episode>, Error> {
        let page = self
            .web_page(&format!("/tv/{id}/season/{number}"), &[])
            .await?;
        episodes(&page, number)
    }
}

fn seasons(page: &str) -> Result<(Vec<SeasonInfo>, String), Error> {
    let doc = Html::parse_document(page);
    let title_path = doc
        .select(&select(".header .title h2 a"))
        .next()
        .and_then(|a| a.attr("href"))
        .and_then(|s| s.split('?').next())
        .filter(|s| s.starts_with("/tv/"))
        .ok_or_else(invalid_page)?;
    let mut seasons = Vec::new();
    for row in doc.select(&select(".season_wrapper .season")) {
        let link = row
            .select(&select("h2 a"))
            .next()
            .ok_or_else(invalid_page)?;
        let season_number = link
            .attr("href")
            .and_then(|s| s.split('?').next()?.rsplit('/').next()?.parse().ok())
            .ok_or_else(invalid_page)?;
        let episode_count = row
            .select(&select("h4"))
            .next()
            .map(text)
            .and_then(|s| {
                s.rsplit_once('共')?
                    .1
                    .trim()
                    .strip_suffix('集')?
                    .trim()
                    .replace(',', "")
                    .parse()
                    .ok()
            })
            .ok_or_else(invalid_page)?;
        let air_date = row
            .select(&select(".season_overview p"))
            .next()
            .map(text)
            .filter(|s| s.contains("首播"))
            .and_then(|s| date(&s));
        seasons.push(SeasonInfo {
            season_number,
            name: text(link),
            episode_count,
            air_date,
        });
    }
    if seasons.is_empty() {
        return Err(invalid_page());
    }
    Ok((seasons, title_path.to_owned()))
}

fn episodes(page: &str, season: u16) -> Result<Vec<Episode>, Error> {
    let doc = Html::parse_document(page);
    let count: usize = doc
        .select(&select(".episode_sort span"))
        .next()
        .and_then(|n| text(n).replace(',', "").parse().ok())
        .ok_or_else(invalid_page)?;
    let title = select(".episode_title h3 a");
    let air = select(".episode_title span.date");
    let badge = select(".episode_type");
    let mut episodes = Vec::new();
    for row in doc.select(&select(".episode_list .episode")) {
        let link = row.select(&title).next().ok_or_else(invalid_page)?;
        if link.attr("data-season-number").and_then(|n| n.parse().ok()) != Some(season) {
            return Err(invalid_page());
        }
        let number = link
            .attr("data-episode-number")
            .and_then(|n| n.parse().ok())
            .ok_or_else(invalid_page)?;
        let air_date = row.select(&air).next().and_then(|n| date(&text(n)));
        let episode_type = row
            .select(&badge)
            .any(|n| text(n).contains("大结局"))
            .then(|| "finale".into());
        episodes.push(Episode {
            number,
            name: text(link),
            air_date,
            episode_type,
        });
    }
    if episodes.len() != count {
        return Err(invalid_page());
    }
    Ok(episodes)
}
