use super::{Error, Subscription};
use chrono::{DateTime, NaiveDate, Utc};
use serde::{Deserialize, Serialize};
use std::collections::{BTreeSet, HashSet};
use std::num::NonZeroU32;

#[derive(Clone, Deserialize, Serialize)]
pub struct Episode {
    #[serde(alias = "episode_number")]
    pub number: NonZeroU32,
    pub air_date: Option<NaiveDate>,
    #[serde(default)]
    pub name: String,
    #[serde(default)]
    pub episode_type: Option<String>,
}

#[derive(Deserialize)]
pub struct Share {
    share_url: String,
    published_at: DateTime<Utc>,
    files: Vec<String>,
}

#[derive(Deserialize)]
pub struct Snapshot {
    pub subscription: Subscription<Option<NonZeroU32>>,
    episodes: Vec<Episode>,
    ended: bool,
    // Required. A failed drive listing must never become an empty directory.
    directory_files: Vec<String>,
    #[serde(default)]
    shares: Vec<Share>,
}

#[derive(Serialize)]
pub struct Selection {
    episode: u32,
    share_url: String,
    file: String,
    target: String,
}

#[derive(Serialize)]
pub struct Preview {
    latest_aired: Option<u32>,
    suggested_start: Option<u32>,
    saved: BTreeSet<u32>,
    missing: BTreeSet<u32>,
    matches: Vec<Selection>,
    unmatched: BTreeSet<u32>,
    can_stop: bool,
}

pub(super) fn aired(episodes: &[Episode], today: NaiveDate) -> BTreeSet<u32> {
    episodes
        .iter()
        .filter(|ep| ep.air_date.is_some_and(|d| d <= today))
        .map(|ep| ep.number.get())
        .collect()
}

pub(super) fn updates(
    aired: &BTreeSet<u32>,
    latest_saved: Option<u32>,
    directory_empty: bool,
) -> Result<BTreeSet<u32>, Error> {
    match latest_saved {
        Some(last) => Ok(aired.iter().copied().filter(|&n| n > last).collect()),
        None if directory_empty => Ok(aired.last().copied().into_iter().collect()),
        None => Err(Error::Invalid(
            "目录非空，但未识别到本季剧集，请检查目录或文件名".into(),
        )),
    }
}

pub(super) fn complete(
    episodes: &[Episode],
    ended: bool,
    latest_saved: Option<u32>,
    today: NaiveDate,
) -> bool {
    ended
        && episodes
            .iter()
            .max_by_key(|ep| ep.number)
            .is_some_and(|ep| {
                Some(ep.number.get()) == latest_saved
                    && ep.air_date.is_some_and(|date| date <= today)
            })
}

impl Snapshot {
    pub fn preview(mut self, today: NaiveDate) -> Result<Preview, Error> {
        let rules = self.subscription.validate()?;
        self.subscription.require_directory()?;
        let aired = aired(&self.episodes, today);
        let latest_aired = aired.last().copied();
        let suggested_start = if self.directory_files.is_empty() {
            latest_aired
        } else {
            None
        };
        let saved: BTreeSet<_> = self
            .directory_files
            .iter()
            .filter_map(|name| rules.identify(name, true))
            .collect();
        let latest_saved = saved.last().copied();
        let missing = updates(&aired, latest_saved, self.directory_files.is_empty())?;
        let can_stop = complete(&self.episodes, self.ended, latest_saved, today);
        let mut unmatched = missing.clone();
        let mut matches = Vec::new();
        self.shares
            .sort_by_key(|share| std::cmp::Reverse(share.published_at));
        let mut seen = HashSet::new();
        for share in self.shares {
            if unmatched.is_empty() {
                break;
            }
            if !seen.insert(share.share_url.clone()) {
                continue;
            }
            for file in share.files {
                let Some(episode) = rules.identify(&file, false) else {
                    continue;
                };
                if unmatched.remove(&episode) {
                    matches.push(Selection {
                        episode,
                        share_url: share.share_url.clone(),
                        target: rules.rename(episode, &file),
                        file,
                    });
                }
            }
        }
        Ok(Preview {
            latest_aired,
            suggested_start,
            saved,
            missing,
            matches,
            unmatched,
            can_stop,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::{Value, json};

    fn preview(input: &Value, day: u32) -> Preview {
        serde_json::from_value::<Snapshot>(input.clone())
            .unwrap()
            .preview(NaiveDate::from_ymd_opt(2026, 1, day).unwrap())
            .unwrap()
    }

    #[test]
    fn empty_directory_only_follows_the_latest_aired_episode() {
        let mut input = json!({
            "subscription":{"tmdb_id":1,"title":"剧","season":1,"keyword":"剧","directory":"/剧","enabled":true},
            "ended":false,"directory_files":[],
            "episodes":[{"number":198},{"number":199,"air_date":"2026-01-02"},{"number":200,"air_date":"2026-01-03"}]
        });
        let first = preview(&input, 3);
        assert!(preview(&input, 1).missing.is_empty());
        assert_eq!(first.suggested_start, Some(200));
        assert_eq!(first.missing, BTreeSet::from([200]));
        input["subscription"]["start"] = json!(198);
        assert_eq!(preview(&input, 2).missing, BTreeSet::from([199]));
        input["directory_files"] = json!(["第199集.mp4"]);
        let today = preview(&input, 2);
        assert!(today.missing.is_empty());
        assert!(!today.can_stop);
        assert_eq!(preview(&input, 3).missing, BTreeSet::from([200]));
        input["episodes"][0]["air_date"] = json!("2026-01-01");
        input["directory_files"] = json!([]);
        assert_eq!(preview(&input, 3).missing, BTreeSet::from([200]));
        input["directory_files"] = json!(["说明.txt", "S02E198.mp4"]);
        let invalid = serde_json::from_value::<Snapshot>(input)
            .unwrap()
            .preview(NaiveDate::from_ymd_opt(2026, 1, 3).unwrap());
        assert!(matches!(invalid, Err(Error::Invalid(msg)) if msg.contains("未识别")));
    }

    #[test]
    fn follow_highest_saved_episode_and_stop_at_the_aired_finale() {
        let mut input = json!({
            "subscription":{"tmdb_id":1,"title":"剧","season":1,"start":195,"keyword":"剧","directory":"/剧","enabled":true},
            "ended":true,
            "episodes":(194..=200).map(|n| json!({"number":n,"air_date":"2026-01-01"})).collect::<Vec<_>>(),
            "directory_files":["195.mp4","196 - 标题.mkv","剧.E197.mp4","第198集.mkv","剧.S01E200.2160p.mkv"],
            "shares":[
                {"share_url":"old","published_at":"2026-01-01T10:20:00Z","files":["E199.4K.mkv","E200.4K.mkv"]},
                {"share_url":"new","published_at":"2026-01-01T10:30:00Z","files":["E194.mp4","S02E199.4K.mp4","第2季.第199集.4K.mp4","E199.4K.srt","E199.1080p.mp4"]}
            ]
        });
        let caught_up = preview(&input, 2);
        assert!(caught_up.missing.is_empty());
        assert!(caught_up.matches.is_empty());
        assert!(caught_up.can_stop);
        input["ended"] = json!(false);
        assert!(!preview(&input, 2).can_stop);
        input["ended"] = json!(true);
        input["directory_files"] = json!(["剧.S01E198.mp4"]);
        input["subscription"]["start"] = json!(200);
        let first = preview(&input, 2);
        assert_eq!(first.missing, BTreeSet::from([199, 200]));
        assert_eq!(first.matches.len(), 2);
        assert_eq!(first.matches[1].file, "E200.4K.mkv");
        assert_eq!(first.matches[0].file, "E199.1080p.mp4");
        assert_eq!(first.matches[0].target, "剧.S01E199.mp4");
        assert!(!first.can_stop);
        input["subscription"]["filter"] = json!("4K");
        input["subscription"]["template"] = json!("{TASKNAME}-{SS}-{E}.{EXT}");
        let filtered = preview(&input, 2);
        assert_eq!(filtered.matches[0].target, "剧-01-199.mkv");
        input["directory_files"]
            .as_array_mut()
            .unwrap()
            .push(json!(filtered.matches[0].target));
        let next = preview(&input, 2);
        assert_eq!(next.missing, BTreeSet::from([200]));
        assert!(!next.can_stop);
        input["directory_files"]
            .as_array_mut()
            .unwrap()
            .push(json!(filtered.matches[1].target));
        let complete = preview(&input, 2);
        assert!(complete.can_stop);
        assert!(complete.matches.is_empty());
        input["directory_files"] = json!(["195.mp4", "196.mp4", "197.mp4", "198.mp4"]);
        let retry = preview(&input, 2);
        assert_eq!(retry.matches.len(), 2);
        assert!(retry.unmatched.is_empty());
    }
}
