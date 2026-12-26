use super::{Entry, Error, Progress};
use chrono::{DateTime, Datelike, Duration, FixedOffset, NaiveTime, Utc};
use serde::{Deserialize, Serialize};
use std::{collections::BTreeSet, num::NonZeroU32};

pub fn beijing() -> FixedOffset {
    FixedOffset::east_opt(8 * 3600).unwrap()
}

mod clock {
    use chrono::NaiveTime;
    use serde::{Deserialize, Deserializer, Serializer};

    pub fn serialize<S: Serializer>(time: &NaiveTime, s: S) -> Result<S::Ok, S::Error> {
        s.collect_str(&time.format("%H:%M"))
    }

    pub fn deserialize<'de, D: Deserializer<'de>>(d: D) -> Result<NaiveTime, D::Error> {
        let text = String::deserialize(d)?;
        NaiveTime::parse_from_str(&text, "%H:%M")
            .map_err(|_| serde::de::Error::custom("请使用 24 小时时间格式 HH:mm"))
    }
}

#[derive(Deserialize, Serialize)]
pub struct CheckWindow {
    days: BTreeSet<u8>,
    #[serde(with = "clock")]
    start: NaiveTime,
    #[serde(with = "clock")]
    end: NaiveTime,
    interval_minutes: NonZeroU32,
    retry_minutes: Option<NonZeroU32>,
}

impl CheckWindow {
    pub fn validate(&self) -> Result<(), Error> {
        if self.days.is_empty() || self.days.iter().any(|day| !(1..=7).contains(day)) {
            return Err(Error::Invalid("请选择有效的重复星期".into()));
        }
        if self.start == self.end {
            return Err(Error::Invalid("开始时间和结束时间不能相同".into()));
        }
        if self
            .retry_minutes
            .is_some_and(|m| m <= self.interval_minutes)
        {
            return Err(Error::Invalid("低频重试间隔须大于时段内检查间隔".into()));
        }
        Ok(())
    }
}

#[derive(Serialize)]
pub struct Plan {
    pub next_check: DateTime<Utc>,
    pub state: &'static str,
    #[serde(skip)]
    pub window_start: Option<DateTime<Utc>>,
}

impl Progress {
    // A stale TMDB listing can be fully saved without including this week's release.
    pub fn caught_up_since(&self, start: DateTime<Utc>) -> bool {
        let day = start.with_timezone(&beijing()).date_naive();
        self.missing.is_empty()
            && self.season.episodes.iter().any(|ep| {
                Some(ep.number.get()) == self.latest && ep.air_date.is_some_and(|date| date >= day)
            })
    }
}

fn minutes(n: NonZeroU32) -> Duration {
    Duration::minutes(i64::from(n.get()))
}

impl Entry {
    pub fn plan(&self, now: DateTime<Utc>, default: NonZeroU32) -> Option<Plan> {
        let sub = &self.subscription;
        if !sub.enabled {
            return None;
        }
        let Some(w) = &sub.window else {
            let interval = minutes(sub.interval_minutes.unwrap_or(default));
            return Some(Plan {
                next_check: self.last.as_ref().map_or(now, |l| l.started + interval),
                state: "定期检查",
                window_start: None,
            });
        };

        let day = now.with_timezone(&beijing()).date_naive();
        let mut starts = (-7..=7)
            .map(|offset| day + Duration::days(offset))
            .filter(|d| w.days.contains(&(d.weekday().number_from_monday() as u8)))
            .map(|d| {
                d.and_time(w.start)
                    .and_local_timezone(beijing())
                    .unwrap()
                    .to_utc()
            });
        let start = starts.clone().take_while(|t| *t <= now).last()?;
        let next = starts.find(|t| *t > now)?;
        let duration = w.end - w.start;
        let end = start
            + if duration < Duration::zero() {
                duration + Duration::days(1)
            } else {
                duration
            };
        let last = self.last.as_ref().filter(|l| l.window_start == Some(start));
        let done = last.is_some()
            && self
                .progress
                .as_ref()
                .is_some_and(|p| p.caught_up_since(start));
        let mut plan = Plan {
            next_check: next,
            state: "等待追更",
            window_start: (now < end).then_some(start),
        };
        if done {
            plan.state = "本轮已追平";
            plan.window_start = Some(start);
            return Some(plan);
        }
        if now < end {
            let due = last.map_or(start, |l| l.started + minutes(w.interval_minutes));
            if due < end {
                return Some(Plan {
                    next_check: due,
                    state: "时段检查",
                    window_start: Some(start),
                });
            }
        }
        // Only a round that actually ran can continue outside its window.
        if let (Some(last), Some(retry)) = (last, w.retry_minutes) {
            let due = end.max(last.started) + minutes(retry);
            if due < next {
                plan.next_check = due;
                plan.state = "低频重试";
                plan.window_start = Some(start);
            }
        }
        Some(plan)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn at(time: &str) -> DateTime<Utc> {
        format!("2026-{time}:00+08:00").parse().unwrap()
    }
    fn show() -> Entry {
        let subscription = serde_json::from_value(json!({
            "title":"仙逆","tmdb_id":223911,"season":1,"enabled":true,
            "keyword":"仙逆","directory":"/仙逆","start":1,
            "window":{"days":[7],"start":"18:00","end":"20:00","interval_minutes":5,"retry_minutes":60}
        })).unwrap();
        Entry {
            id: 1,
            subscription,
            progress: None,
            last: None,
        }
    }
    fn due(entry: &Entry, now: &str, expected: &str) {
        let plan = entry.plan(at(now), NonZeroU32::new(60).unwrap()).unwrap();
        assert_eq!(plan.next_check, at(expected), "{now} {}", plan.state);
    }
    fn checked(entry: &mut Entry, start: &str, last: &str) {
        entry.last = Some(serde_json::from_value(json!({
            "trigger":"定时","started":at(last),"window_start":at(start),"elapsed_ms":30,"status":"等待资源"
        })).unwrap());
    }

    #[test]
    fn weekly_window_waits_for_air_date_then_stops_until_next_week() {
        let mut entry = show();
        due(&entry, "12-19T20:00", "12-20T18:00");
        due(&entry, "12-20T18:00", "12-20T18:00");
        checked(&mut entry, "12-20T18:00", "12-20T18:00");
        entry.progress = Some(serde_json::from_value(json!({
            "latest":172,"season":{"ended":false,"episodes":[{"number":172,"air_date":"2026-12-13"}]},
            "files":{"172":{"name":"172.mp4","source":null}},"missing":[],"complete":false
        })).unwrap());
        due(&entry, "12-20T18:03", "12-20T18:05");
        let progress = entry.progress.as_mut().unwrap();
        progress
            .season
            .episodes
            .push(serde_json::from_value(json!({"number":173,"air_date":"2026-12-20"})).unwrap());
        progress.latest = Some(173);
        progress.missing.insert(173);
        due(&entry, "12-20T18:04", "12-20T18:05");
        let progress = entry.progress.as_mut().unwrap();
        progress.files.insert(
            173,
            serde_json::from_value(json!({"name":"173.mp4","source":null})).unwrap(),
        );
        progress.missing.clear();
        due(&entry, "12-20T18:06", "12-27T18:00");
        due(&entry, "12-21T12:00", "12-27T18:00");
        due(&entry, "12-27T18:01", "12-27T18:00");
    }

    #[test]
    fn timeout_only_retries_started_rounds_and_respects_the_next_window() {
        let mut entry = show();
        due(&entry, "12-20T20:00", "12-27T18:00");
        checked(&mut entry, "12-20T18:00", "12-20T19:56");
        due(&entry, "12-20T19:59", "12-20T21:00");
        due(&entry, "12-20T20:00", "12-20T21:00");
        checked(&mut entry, "12-20T18:00", "12-20T21:02");
        due(&entry, "12-20T21:30", "12-20T22:02");
        let window = entry.subscription.window.as_mut().unwrap();
        window.days.insert(1);
        checked(&mut entry, "12-20T18:00", "12-21T17:30");
        due(&entry, "12-21T17:31", "12-21T18:00");
        due(&entry, "12-21T18:00", "12-21T18:00");
    }

    #[test]
    fn overnight_window_and_periodic_schedule() {
        let mut entry = show();
        let w = entry.subscription.window.as_mut().unwrap();
        w.end = NaiveTime::from_hms_opt(2, 0, 0).unwrap();
        w.retry_minutes = None;
        checked(&mut entry, "12-20T18:00", "12-20T23:59");
        due(&entry, "12-21T00:01", "12-21T00:04");
        checked(&mut entry, "12-20T18:00", "12-21T01:58");
        let last_minutes = entry
            .plan(at("12-21T01:59"), NonZeroU32::new(60).unwrap())
            .unwrap();
        assert_eq!(last_minutes.window_start, Some(at("12-20T18:00")));
        assert_eq!(last_minutes.next_check, at("12-27T18:00"));
        due(&entry, "12-21T02:00", "12-27T18:00");
        checked(&mut entry, "12-20T18:00", "12-20T23:59");
        entry.subscription.window = None;
        due(&entry, "12-21T00:01", "12-21T00:59");
        entry.subscription.interval_minutes = NonZeroU32::new(15);
        due(&entry, "12-21T00:01", "12-21T00:14");
        entry.subscription.enabled = false;
        assert!(
            entry
                .plan(at("12-21T00:01"), NonZeroU32::new(60).unwrap())
                .is_none()
        );
    }
}
