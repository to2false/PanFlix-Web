use super::{
    Error, Remote, Season, Settings, Subscription, TransferOutcome,
    preview::{aired, complete, gaps},
};
use chrono::{DateTime, Local, NaiveDate, Utc};
use serde::{Deserialize, Serialize};
use std::{
    collections::{BTreeMap, BTreeSet},
    time::Instant,
};

#[derive(Clone, Copy, PartialEq, Serialize, Deserialize)]
pub enum Trigger {
    #[serde(rename = "预览")]
    Preview,
    #[serde(rename = "手动")]
    Manual,
    #[serde(rename = "定时")]
    Scheduled,
}

#[derive(Serialize, Deserialize)]
pub struct Summary {
    pub started: DateTime<Utc>,
    pub status: String,
    pub trigger: Trigger,
    pub elapsed_ms: u64,
}

#[derive(Serialize, Deserialize)]
pub struct Saved {
    pub name: String,
    pub source: Option<String>,
}
#[derive(Serialize, Deserialize)]
pub struct Progress {
    pub season: Season,
    pub latest: Option<u32>,
    pub next: Option<NaiveDate>,
    pub files: BTreeMap<u32, Saved>,
    pub missing: BTreeSet<u32>,
    pub complete: bool,
}

#[derive(Serialize, Deserialize)]
pub struct Match {
    pub episode: u32,
    pub channel: String,
    pub title: String,
    pub share_url: String,
    pub path: String,
    pub file: String,
    pub target: String,
    pub result: String,
}

#[derive(Serialize, Deserialize)]
pub struct Task {
    #[serde(flatten)]
    pub summary: Summary,
    pub title: String,
    pub before: BTreeSet<u32>,
    pub progress: Option<Progress>,
    pub searched: Option<usize>,
    pub matches: Vec<Match>,
    pub warnings: Vec<String>,
}

impl Task {
    pub async fn check(
        remote: &dyn Remote,
        settings: &Settings,
        mut sub: Subscription,
        previous: Option<Progress>,
        trigger: Trigger,
    ) -> Self {
        let timer = Instant::now();
        let mut task = Task {
            summary: Summary {
                started: Utc::now(),
                status: String::new(),
                trigger,
                elapsed_ms: 0,
            },
            title: format!("{} · 第 {} 季", sub.title, sub.season),
            before: BTreeSet::new(),
            progress: None,
            searched: None,
            matches: vec![],
            warnings: vec![],
        };
        if sub.use_defaults {
            sub.filter = settings.filter.clone();
            sub.template = settings.template.clone();
        }
        let dry = trigger == Trigger::Preview;
        task.summary.status = match task.execute(remote, &mut sub, previous, dry).await {
            Ok(status) => status.into(),
            Err(err) => err.to_string(),
        };
        task.summary.elapsed_ms = timer.elapsed().as_millis() as u64;
        task
    }

    async fn execute(
        &mut self,
        remote: &dyn Remote,
        sub: &mut Subscription,
        previous: Option<Progress>,
        dry: bool,
    ) -> Result<&'static str, Error> {
        let rules = sub.validate()?;
        let season = remote.season(sub.tmdb_id, sub.season).await?;
        let dir = remote.directory(&sub.directory).await?;
        let today = Local::now().date_naive();
        let start = sub.start.get();
        let broadcast = aired(&season.episodes, today);
        let mut files = BTreeMap::new();
        for file in dir.files.iter().filter(|f| !f.dir) {
            if let Some(n) = rules.identify(&file.name, true) {
                let source = previous
                    .as_ref()
                    .and_then(|p| p.files.get(&n))
                    .filter(|old| old.name == file.name)
                    .and_then(|old| old.source.clone());
                files.insert(
                    n,
                    Saved {
                        name: file.name.clone(),
                        source,
                    },
                );
            }
        }
        self.before = files.keys().copied().collect();
        let mut pending = gaps(&broadcast, &self.before, start);
        let next = season
            .episodes
            .iter()
            .filter_map(|e| e.air_date)
            .filter(|d| *d > today)
            .min();
        let progress = self.progress.insert(Progress {
            latest: broadcast.last().copied(),
            next,
            files,
            missing: pending.clone(),
            season,
            complete: false,
        });
        let mut failed = BTreeSet::new();
        if !pending.is_empty() {
            let results = remote.search(&sub.keyword).await?;
            self.searched = Some(results.resources.len());
            self.warnings = results.warnings;
            for resource in results.resources {
                if pending.is_empty() {
                    break;
                }
                let shared = match remote.resolve(&resource.link).await {
                    Ok(files) => files,
                    Err(err) => {
                        self.warnings
                            .push(format!("{} · {err}", resource.link.share_url));
                        continue;
                    }
                };
                let mut batch = vec![];
                let offset = self.matches.len();
                for file in &shared.files {
                    let Some(n) = rules.identify(&file.name, false) else {
                        continue;
                    };
                    if !pending.remove(&n) {
                        continue;
                    }
                    self.matches.push(Match {
                        episode: n,
                        channel: resource.channel.clone(),
                        title: resource.title.clone(),
                        share_url: resource.link.share_url.clone(),
                        path: file.path.clone(),
                        file: file.name.clone(),
                        target: rules.rename(n, &file.name),
                        result: "仅预览".into(),
                    });
                    batch.push(file);
                }
                if dry || batch.is_empty() {
                    continue;
                }
                let outcomes = match remote.transfer(&shared, &batch, &dir.fid).await {
                    Ok(outcomes) => outcomes,
                    Err(err) => {
                        for hit in &mut self.matches[offset..] {
                            failed.insert(hit.episode);
                            if matches!(err, Error::TransferRejected(_)) {
                                pending.insert(hit.episode);
                            }
                            hit.result = format!("转存失败 · {err}");
                        }
                        self.warnings.push(err.to_string());
                        continue;
                    }
                };
                for (hit, outcome) in self.matches[offset..].iter_mut().zip(outcomes) {
                    let TransferOutcome::Saved(id) = outcome else {
                        failed.insert(hit.episode);
                        hit.result = if matches!(outcome, TransferOutcome::NotSaved) {
                            pending.insert(hit.episode);
                            "转存失败 · 未保存文件".into()
                        } else {
                            "转存失败 · 未确认目标文件".into()
                        };
                        self.warnings.push(hit.result.clone());
                        continue;
                    };
                    failed.remove(&hit.episode);
                    hit.result = "已转存".into();
                    let mut name = hit.target.clone();
                    if hit.file != hit.target
                        && let Err(err) = remote.rename(&id, &hit.target).await
                    {
                        name = hit.file.clone();
                        hit.result = format!("已转存，重命名失败 · {err}");
                        self.warnings.push(hit.result.clone());
                    }
                    progress.files.insert(
                        hit.episode,
                        Saved {
                            name,
                            source: Some(hit.share_url.clone()),
                        },
                    );
                    progress.missing.remove(&hit.episode);
                }
            }
        }
        let saved = progress.files.keys().copied().collect();
        progress.complete = complete(
            &progress.season.episodes,
            progress.season.ended,
            start,
            &saved,
            today,
        );
        Ok(if dry {
            "预览完成"
        } else if progress.complete {
            "已完结并存齐"
        } else if progress.missing.is_empty() {
            "已追平"
        } else if !failed.is_empty() {
            "转存失败"
        } else if self.searched == Some(0) {
            "搜索无结果"
        } else if !self.warnings.is_empty() {
            "未存齐，详见记录"
        } else {
            "等待资源"
        })
    }
}
