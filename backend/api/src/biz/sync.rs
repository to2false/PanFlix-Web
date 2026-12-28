use super::{
    Error, Remote, Rules, Season, Settings, Subscription, TransferOutcome,
    preview::{aired, complete, updates},
};
use chrono::{DateTime, NaiveDate, Utc};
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
    #[serde(skip_serializing_if = "Option::is_none")]
    pub window_start: Option<DateTime<Utc>>,
    pub status: String,
    pub trigger: Trigger,
    pub elapsed_ms: u64,
}

#[derive(Serialize, Deserialize)]
pub struct Saved {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub fid: Option<String>,
    pub name: String,
    pub source: Option<String>,
    pub size: Option<u64>,
}
#[derive(Serialize, Deserialize)]
pub struct Progress {
    pub scanned_at: Option<DateTime<Utc>>,
    #[serde(default)]
    pub recent: Vec<u32>,
    pub season: Season,
    pub latest: Option<u32>,
    pub next: Option<NaiveDate>,
    pub files: BTreeMap<u32, Saved>,
    pub missing: BTreeSet<u32>,
    pub complete: bool,
}

impl Progress {
    pub fn latest_saved(&self) -> Option<u32> {
        self.files.keys().next_back().copied()
    }

    // Existing snapshots may still include gaps below the last saved episode.
    pub fn retain_updates(&mut self) {
        let last = self.latest_saved();
        self.missing.retain(|n| match last {
            Some(saved) => *n > saved,
            None => Some(*n) == self.latest,
        });
    }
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

pub struct Scan {
    pub progress: Progress,
    rules: Rules,
    fid: String,
    today: NaiveDate,
}

impl Subscription {
    pub fn rules(&mut self, settings: &Settings) -> Result<Rules, Error> {
        if self.use_defaults {
            self.filter = settings.filter.clone();
            self.template = settings.template.clone();
        }
        self.validate()
    }

    pub async fn scan(
        &mut self,
        remote: &dyn Remote,
        settings: &Settings,
        previous: Option<Progress>,
    ) -> Result<Scan, Error> {
        let rules = self.rules(settings)?;
        let path = self.require_directory()?;
        let season = remote.season(self.tmdb_id, self.season).await?;
        let dir = remote.directory(path).await?;
        let now = Utc::now().with_timezone(&super::beijing());
        let today = now.date_naive();
        let broadcast = aired(&season.episodes, today);
        let mut files = BTreeMap::new();
        let mut recent = Vec::new();
        for file in dir.files.iter().filter(|f| !f.dir) {
            if let Some(n) = rules.identify(&file.name, true) {
                // Quark lists files by descending update time, independent of episode order.
                if recent.len() < 3 && !files.contains_key(&n) {
                    recent.push(n);
                }
                let source = previous
                    .as_ref()
                    .and_then(|p| p.files.get(&n))
                    .filter(|old| old.name == file.name)
                    .and_then(|old| old.source.clone());
                files.insert(
                    n,
                    Saved {
                        fid: Some(file.fid.clone()),
                        name: file.name.clone(),
                        source,
                        size: file.size,
                    },
                );
            }
        }
        let last = files.keys().next_back().copied();
        let missing = updates(&broadcast, last, dir.files.is_empty())?;
        let next = season
            .episodes
            .iter()
            .filter_map(|e| e.air_date)
            .filter(|d| *d > today)
            .min();
        let progress = Progress {
            scanned_at: Some(now.into()),
            recent,
            latest: broadcast.last().copied(),
            next,
            files,
            missing,
            complete: complete(&season.episodes, season.ended, last, today),
            season,
        };
        Ok(Scan {
            progress,
            rules,
            fid: dir.fid,
            today,
        })
    }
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
                window_start: None,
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
        let dry = trigger == Trigger::Preview;
        task.summary.status = match task
            .execute(remote, settings, &mut sub, previous, dry)
            .await
        {
            Ok(status) => status.into(),
            Err(err) => err.to_string(),
        };
        task.summary.elapsed_ms = timer.elapsed().as_millis() as u64;
        task
    }

    async fn execute(
        &mut self,
        remote: &dyn Remote,
        settings: &Settings,
        sub: &mut Subscription,
        previous: Option<Progress>,
        dry: bool,
    ) -> Result<&'static str, Error> {
        let Scan {
            progress,
            rules,
            fid,
            today,
        } = sub.scan(remote, settings, previous).await?;
        self.before = progress.files.keys().copied().collect();
        let mut pending = progress.missing.clone();
        let progress = self.progress.insert(progress);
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
                let outcomes = match remote.transfer(&shared, &batch, &fid).await {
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
                for ((hit, file), outcome) in
                    self.matches[offset..].iter_mut().zip(batch).zip(outcomes)
                {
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
                            fid: Some(id),
                            name,
                            source: Some(hit.share_url.clone()),
                            size: file.size,
                        },
                    );
                    progress.recent.insert(0, hit.episode);
                    progress.recent.truncate(3);
                    progress.missing.remove(&hit.episode);
                }
            }
        }
        progress.retain_updates();
        progress.complete = complete(
            &progress.season.episodes,
            progress.season.ended,
            progress.latest_saved(),
            today,
        );
        Ok(if dry {
            "预览完成"
        } else if progress.complete {
            "已完结并追平"
        } else if progress.missing.is_empty() {
            "已追平"
        } else if !failed.is_empty() {
            "转存失败"
        } else if self.searched == Some(0) {
            "搜索无结果"
        } else if !self.warnings.is_empty() {
            "尚未追平，详见记录"
        } else {
            "等待资源"
        })
    }
}
