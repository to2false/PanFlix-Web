mod external;
mod nas;
mod quark;
pub mod storage;
mod telegram;
mod tmdb_web;
use crate::biz::{
    Entry, EpisodeProgress, Error, Progress, Repository, Settings, Subscription, Task,
};
pub use external::Clients;
use rusqlite::OptionalExtension;
use rusqlite::{Connection, params};
use std::path::PathBuf;

pub struct Store(PathBuf);

impl Store {
    pub fn open(path: PathBuf) -> Result<Self, Error> {
        let store = Self(path);
        store.with_connection(|db| {
            db.execute_batch(include_str!(
                "../../../database/migrations/001_subscriptions.sql"
            ))?;
            let version = db.query_row("PRAGMA user_version", [], |r| r.get::<_, i64>(0))?;
            if version < 2 {
                let tx = db.transaction()?;
                tx.execute_batch(include_str!("../../../database/migrations/002_sync.sql"))?;
                tx.commit()?;
            }
            if version < 3 {
                let tx = db.transaction()?;
                tx.execute_batch(include_str!("../../../database/migrations/003_window.sql"))?;
                tx.commit()?;
            }
            if version < 4 {
                let tx = db.transaction()?;
                tx.execute_batch(include_str!("../../../database/migrations/004_nas.sql"))?;
                tx.commit()?;
            }
            db.execute(
                "UPDATE nas_downloads SET state=?,attempts=0,transferred=0 WHERE state=?",
                params![crate::biz::nas::WAITING, crate::biz::nas::RUNNING],
            )?;
            Ok(())
        })?;
        Ok(store)
    }

    fn with_connection<T>(
        &self,
        run: impl FnOnce(&mut Connection) -> Result<T, Error>,
    ) -> Result<T, Error> {
        let mut db = Connection::open(&self.0)?;
        db.pragma_update(None, "foreign_keys", true)?;
        let result = run(&mut db);
        db.close().map_err(|(_, cause)| cause)?;
        result
    }
}

impl From<rusqlite::Error> for Error {
    fn from(cause: rusqlite::Error) -> Self {
        if cause
            .sqlite_error()
            .is_some_and(|e| e.extended_code == rusqlite::ffi::SQLITE_CONSTRAINT_UNIQUE)
        {
            return Error::Duplicate;
        }
        eprintln!("SQLite: {cause}");
        Error::Storage
    }
}

fn decode<T: serde::de::DeserializeOwned>(s: String) -> rusqlite::Result<T> {
    serde_json::from_str(&s).map_err(|e| {
        rusqlite::Error::FromSqlConversionFailure(0, rusqlite::types::Type::Text, Box::new(e))
    })
}
fn decode_progress(value: String) -> rusqlite::Result<Progress> {
    let mut progress: Progress = decode(value)?;
    progress.retain_updates();
    Ok(progress)
}

fn encode(value: &impl serde::Serialize) -> Result<String, Error> {
    serde_json::to_string(value).map_err(|_| Error::Storage)
}

impl Repository for Store {
    fn settings(&self) -> Result<Settings, Error> {
        self.with_connection(|db| {
            Ok(db
                .query_row("SELECT body FROM settings WHERE id=1", [], |row| {
                    decode(row.get(0)?)
                })
                .optional()?
                .unwrap_or_default())
        })
    }
    fn configure(&self, s: &Settings) -> Result<(), Error> {
        self.with_connection(|db| {
            db.execute(
                "INSERT OR REPLACE INTO settings(id,body) VALUES(1,?)",
                [encode(s)?],
            )?;
            Ok(())
        })
    }
    fn refresh_quark_cookie(&self, previous: &str, updated: &str) -> Result<(), Error> {
        self.with_connection(|db| {
            db.execute(
                "UPDATE settings SET body=json_set(body,'$.cookie',?1)
                 WHERE id=1 AND json_extract(body,'$.cookie')=?2",
                params![updated, previous],
            )?;
            Ok(())
        })
    }
    fn set_directory(&self, id: i64, link: Option<(&str, &Progress)>) -> Result<(), Error> {
        // The existing NOT NULL column stores an unlinked subscription as an empty path.
        let path = link.map_or("", |(path, _)| path);
        let progress = link.map(|(_, progress)| encode(progress)).transpose()?;
        self.with_connection(|db| {
            let tx = db.transaction()?;
            let changed = tx
                .query_row(
                    "SELECT directory<>? FROM subscriptions WHERE id=?",
                    params![path, id],
                    |r| r.get::<_, bool>(0),
                )
                .optional()?
                .ok_or(Error::Missing)?;
            if changed {
                nas::detach(&tx, id)?;
            }
            if tx.execute(
                "UPDATE subscriptions SET directory=?1, progress=?2,
                 enabled=CASE WHEN ?1='' THEN 0 ELSE enabled END,
                 last_check=CASE WHEN directory=?1 THEN last_check END WHERE id=?3",
                params![path, progress, id],
            )? == 0
            {
                return Err(Error::Missing);
            }
            if let Some((_, snapshot)) = link {
                nas::new_episodes(&tx, id, snapshot)?;
            }
            tx.commit()?;
            Ok(())
        })
    }

    fn record(&self, id: i64, t: &Task) -> Result<(), Error> {
        self.with_connection(|db| {
            let tx = db.transaction()?;
            let stop = t.progress.as_ref().is_some_and(|p| p.complete);
            tx.execute(
                "INSERT INTO tasks(subscription_id,body) VALUES (?,?)",
                params![id, encode(t)?],
            )?;
            tx.execute(
                "UPDATE subscriptions SET last_check=?,progress=coalesce(?,progress),
                enabled=CASE WHEN ? THEN 0 ELSE enabled END WHERE id=?",
                params![
                    encode(&t.summary)?,
                    t.progress.as_ref().map(encode).transpose()?,
                    stop,
                    id
                ],
            )?;
            if let Some(snapshot) = &t.progress {
                nas::new_episodes(&tx, id, snapshot)?;
            }
            tx.commit()?;
            Ok(())
        })
    }
    fn history(&self, id: Option<i64>) -> Result<Vec<Task>, Error> {
        self.with_connection(|db| {
            let mut stmt = db.prepare(
                "SELECT body FROM tasks WHERE ?1 IS NULL OR subscription_id=?1
                 ORDER BY id DESC LIMIT 100",
            )?;
            Ok(stmt
                .query_map([id], |r| decode(r.get(0)?))?
                .collect::<rusqlite::Result<_>>()?)
        })
    }

    fn list(&self) -> Result<Vec<Entry>, Error> {
        self.with_connection(|db| {
            let mut stmt = db.prepare("SELECT id, tmdb_id, title, season, keyword, NULLIF(directory,''), start, filter,
                                       template, interval_minutes, enabled, poster, use_defaults, last_check, progress, check_window
                                       FROM subscriptions ORDER BY id DESC")?;
            let entries = stmt.query_map([], |row| Ok(Entry {
                id: row.get(0)?,
                subscription: Subscription {
                    tmdb_id: row.get(1)?, title: row.get(2)?, season: row.get(3)?,
                    keyword: row.get(4)?, directory: row.get(5)?, start: row.get(6)?,
                    filter: row.get(7)?, template: row.get(8)?, interval_minutes: row.get(9)?,
                    window: row.get::<_, Option<String>>(15)?.map(decode).transpose()?,
                    enabled: row.get(10)?, poster: row.get(11)?, use_defaults: row.get(12)?,
                },
                last: row.get::<_, Option<String>>(13)?.map(decode).transpose()?,
                progress: row.get::<_, Option<String>>(14)?.map(decode_progress).transpose()?,
            }))?;
            Ok(entries.collect::<rusqlite::Result<_>>()?)
        })
    }

    fn episode_progress(&self, id: i64) -> Result<EpisodeProgress, Error> {
        self.with_connection(|db| {
            let (progress, latest) = db.query_row(
                "SELECT progress, (SELECT body FROM tasks WHERE subscription_id = ?1 ORDER BY id DESC LIMIT 1)
                 FROM subscriptions WHERE id = ?1 AND progress IS NOT NULL",
                [id],
                |row| Ok((row.get::<_, String>(0)?, row.get::<_, Option<String>>(1)?)),
            ).optional()?.ok_or(Error::Missing)?;
            let progress = decode_progress(progress)?;
            // A directory refresh has no task. Only show matches from this snapshot.
            let task = latest.map(decode::<Task>).transpose()?.filter(|t| {
                match &t.progress {
                    Some(p) => p.scanned_at == progress.scanned_at,
                    None => progress.scanned_at.is_none_or(|at| at <= t.summary.started),
                }
            });
            Ok(EpisodeProgress {
                progress,
                stale: task.as_ref().is_some_and(|t| t.progress.is_none()),
                searched: task.as_ref().and_then(|t| t.searched),
                matches: task.map(|t| t.matches).unwrap_or_default(),
            })
        })
    }

    fn save(&self, id: Option<i64>, s: &Subscription) -> Result<i64, Error> {
        self.with_connection(|db| {
            let fields = params![
                s.tmdb_id,
                s.title,
                s.season,
                s.keyword,
                s.directory.as_deref().unwrap_or_default(),
                s.start,
                s.filter,
                s.template,
                s.interval_minutes,
                s.enabled,
                s.poster,
                s.use_defaults,
                s.window.as_ref().map(encode).transpose()?,
                id
            ];
            if let Some(id) = id {
                let tx = db.transaction()?;
                let changed_source = tx.query_row(
                    "SELECT tmdb_id<>? OR season<>? OR directory<>? FROM subscriptions WHERE id=?",
                    params![s.tmdb_id,s.season,s.directory.as_deref().unwrap_or_default(),id],
                    |r|r.get::<_,bool>(0),
                ).optional()?.ok_or(Error::Missing)?;
                if changed_source {
                    nas::detach(&tx, id)?;
                }
                let changed = tx.execute(
                    "UPDATE subscriptions SET tmdb_id=?1, title=?2, season=?3,
                    keyword=?4, directory=?5, start=?6, filter=?7, template=?8, interval_minutes=?9,
                    enabled=?10,poster=?11,use_defaults=?12,check_window=?13,
                    last_check=CASE WHEN tmdb_id=?1 AND season=?3 AND directory=?5 AND start=?6 THEN last_check END,
                    progress=CASE WHEN tmdb_id=?1 AND season=?3 AND directory=?5 AND start=?6 THEN progress END WHERE id=?14",
                    fields,
                )?;
                if changed == 0 {
                    return Err(Error::Missing);
                }
                tx.commit()?;
                Ok(id)
            } else {
                db.execute(
                    "INSERT INTO subscriptions (tmdb_id,title,season,keyword,directory,start,
                    filter,template,interval_minutes,enabled,poster,use_defaults,check_window,id) VALUES (?,?,?,?,?,?,?,?,?,?,?,?,?,?)",
                    fields,
                )?;
                Ok(db.last_insert_rowid())
            }
        })
    }

    fn delete(&self, id: i64) -> Result<(), Error> {
        self.with_connection(|db| {
            let tx = db.transaction()?;
            nas::detach(&tx, id)?;
            if tx.execute("DELETE FROM subscriptions WHERE id=?", [id])? == 0 {
                return Err(Error::Missing);
            }
            tx.commit()?;
            Ok(())
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn upgrade_preserves_periodic_subscriptions_and_window_edits() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("v2.db");
        let db = Connection::open(&path).unwrap();
        db.execute_batch(include_str!(
            "../../../database/migrations/001_subscriptions.sql"
        ))
        .unwrap();
        db.execute_batch(include_str!("../../../database/migrations/002_sync.sql"))
            .unwrap();
        db.execute("INSERT INTO subscriptions (tmdb_id,season,title,keyword,directory,start,filter,template,interval_minutes,enabled)
            VALUES (1,1,'仙逆','仙逆','/仙逆/',1,'','{TASKNAME}.{SXX}E{E}.{EXT}',30,1)", []).unwrap();
        drop(db);
        let store = Store::open(path.clone()).unwrap();
        let item = store.list().unwrap().pop().unwrap();
        assert!(item.subscription.enabled);
        assert_eq!(item.subscription.interval_minutes.unwrap().get(), 30);
        let mut body = serde_json::to_value(item.subscription).unwrap();
        assert!(body["window"].is_null());
        let window = serde_json::json!({"days":[7],"start":"18:00","end":"20:00","interval_minutes":5,"retry_minutes":60});
        body["window"] = window.clone();
        let mut edited: Subscription = serde_json::from_value(body).unwrap();
        edited.validate().unwrap();
        store.save(Some(item.id), &edited).unwrap();
        let restored = Store::open(path).unwrap().list().unwrap().pop().unwrap();
        assert_eq!(
            serde_json::to_value(restored.subscription).unwrap()["window"],
            window
        );
    }

    #[test]
    fn subscription_survives_reopen_and_failed_transactions() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("test.db");
        let store = Store::open(path.clone()).unwrap();
        let mut item: Subscription = serde_json::from_value(serde_json::json!({
            "tmdb_id":1,"title":"剧","season":1,"start":198,"keyword":"剧","directory":"/剧","enabled":true
        })).unwrap();
        let id = store.save(None, &item).unwrap();
        item.season = 2;
        let second = store.save(None, &item).unwrap();
        let store = Store::open(path).unwrap();
        for _ in 0..100 {
            item.enabled = !item.enabled;
            store.save(Some(second), &item).unwrap();
            store
                .with_connection(|db| {
                    let mut statement = db.prepare("SELECT start FROM subscriptions")?;
                    let mut rows = statement.query([])?;
                    assert_eq!(rows.next()?.unwrap().get::<_, u32>(0)?, 198);
                    Ok(())
                })
                .unwrap();
            let failure = store.with_connection(|db| {
                let tx = db.transaction()?;
                tx.execute("UPDATE subscriptions SET start=1", [])?;
                tx.execute("UPDATE subscriptions SET season=1 WHERE id=?", [second])?;
                tx.commit()?;
                Ok(())
            });
            assert!(matches!(failure, Err(Error::Duplicate)));
            let entries = store.list().unwrap();
            assert_eq!(entries.len(), 2);
            assert_eq!(entries[0].subscription.enabled, item.enabled);
            assert!(entries.iter().all(|e| e.subscription.start.get() == 198));
        }
        store.delete(id).unwrap();
        assert_eq!(store.list().unwrap().len(), 1);
        assert!(matches!(store.save(Some(id), &item), Err(Error::Missing)));
    }
}
