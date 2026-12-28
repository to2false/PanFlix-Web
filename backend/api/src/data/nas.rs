use super::Store;
use crate::biz::{Error, Progress, Saved, nas::*};
use rusqlite::{Connection, OptionalExtension, Row, params};

fn storage_row(r: &Row) -> rusqlite::Result<Storage> {
    Ok(Storage {
        id: r.get("id")?,
        name: r.get("name")?,
        kind: r.get("kind")?,
        address: r.get("address")?,
        username: r.get("username")?,
        password: r.get("password")?,
        directory: r.get("directory")?,
    })
}
fn job_row(r: &Row) -> rusqlite::Result<Download> {
    Ok(Download {
        id: r.get("id")?,
        link_id: r.get("link_id")?,
        storage_name: r.get("storage_name")?,
        temp_name: r.get("temp_name")?,
        title: r.get("title")?,
        episode: r.get("episode")?,
        fid: r.get("fid")?,
        name: r.get("name")?,
        size: r.get("size")?,
        state: r.get("state")?,
        transferred: r.get("transferred")?,
        message: r.get("message")?,
        attempts: r.get("attempts")?,
        retry_at: r.get("retry_at")?,
        storage_id: r.get("storage_id")?,
        directory: r.get("directory")?,
    })
}
const JOBS: &str = "SELECT d.*,l.storage_id,l.directory,s.name AS storage_name
     FROM nas_downloads d JOIN nas_links l ON l.id=d.link_id
     JOIN nas_storages s ON s.id=l.storage_id";
fn link(db: &Connection, id: i64) -> Result<Option<NasLink>, Error> {
    Ok(db
        .query_row(
            "SELECT l.id,storage_id,directory,enabled,latest,
      (SELECT count(*) FROM nas_downloads WHERE link_id=l.id AND state IN (?2,?3,?4)),
      (SELECT count(*) FROM nas_downloads WHERE link_id=l.id AND state=?5)
      FROM nas_links l WHERE subscription_id=?1 AND deleted_at IS NULL",
            params![id, WAITING, RUNNING, PAUSED, FAILED],
            |r| {
                Ok(NasLink {
                    id: r.get(0)?,
                    storage_id: r.get(1)?,
                    directory: r.get(2)?,
                    enabled: r.get(3)?,
                    latest: r.get(4)?,
                    pending: r.get(5)?,
                    failed: r.get(6)?,
                })
            },
        )
        .optional()?)
}
pub(super) fn detach(db: &Connection, id: i64) -> Result<(), Error> {
    db.execute(
        "UPDATE nas_downloads SET state=?1, message='关联已解除',updated_at=CURRENT_TIMESTAMP
         WHERE link_id IN (SELECT id FROM nas_links WHERE subscription_id=?2 AND deleted_at IS NULL)
         AND state<>?3",
        params![DETACHED, id, DONE],
    )?;
    db.execute(
        "UPDATE nas_links SET deleted_at=CURRENT_TIMESTAMP,updated_at=CURRENT_TIMESTAMP
         WHERE subscription_id=? AND deleted_at IS NULL",
        [id],
    )?;
    Ok(())
}
fn insert(db: &Connection, link_id: i64, n: u32, file: &Saved) -> Result<usize, Error> {
    let Some(fid) = &file.fid else { return Ok(0) };
    Ok(db.execute("INSERT INTO nas_downloads(link_id,title,episode,fid,name,size)
      SELECT ?1,s.title,?2,?3,?4,?5 FROM nas_links l JOIN subscriptions s ON s.id=l.subscription_id
      WHERE l.id=?1 AND NOT EXISTS(SELECT 1 FROM nas_downloads WHERE link_id=?1 AND episode=?2 AND state<>?6)",
      params![link_id,n,fid,file.name,file.size,DONE])?)
}

// Persist new episodes in the same transaction as the Quark snapshot. Never contact the NAS here.
pub(super) fn new_episodes(db: &Connection, id: i64, progress: &Progress) -> Result<(), Error> {
    let active = db
        .query_row(
            "SELECT id,after_episode FROM nas_links
         WHERE subscription_id=? AND enabled=1 AND deleted_at IS NULL",
            [id],
            |r| Ok((r.get::<_, i64>(0)?, r.get::<_, u32>(1)?)),
        )
        .optional()?;
    let Some((key, after)) = active else {
        return Ok(());
    };
    for (n, file) in progress
        .files
        .range((std::ops::Bound::Excluded(after), std::ops::Bound::Unbounded))
    {
        insert(db, key, *n, file)?;
    }
    if let Some(latest) = progress.latest_saved().filter(|n| *n > after) {
        db.execute(
            "UPDATE nas_links SET after_episode=?,updated_at=CURRENT_TIMESTAMP WHERE id=?",
            params![latest, key],
        )?;
    }
    Ok(())
}

impl NasRepository for Store {
    fn storages(&self) -> Result<Vec<Storage>, Error> {
        self.with_connection(|db| {
            Ok(db
                .prepare("SELECT * FROM nas_storages WHERE deleted_at IS NULL ORDER BY id")?
                .query_map([], storage_row)?
                .collect::<rusqlite::Result<_>>()?)
        })
    }
    fn storage(&self, id: i64) -> Result<Storage, Error> {
        self.with_connection(|db| {
            db.query_row(
                "SELECT * FROM nas_storages WHERE id=? AND deleted_at IS NULL",
                [id],
                storage_row,
            )
            .optional()?
            .ok_or_else(|| Error::Invalid("存储不存在".into()))
        })
    }
    fn save_storage(&self, input: &Storage) -> Result<i64, Error> {
        self.with_connection(|db| {
            let fields = params![
                input.name, input.kind, input.address, input.username,
                input.password, input.directory, input.id
            ];
            if let Some(id) = input.id {
                let count = db.execute(
                    "UPDATE nas_storages
                     SET name=?1,kind=?2,address=?3,username=?4,password=?5,directory=?6,updated_at=CURRENT_TIMESTAMP
                     WHERE id=?7 AND deleted_at IS NULL AND ((kind=?2 AND address=?3) OR NOT EXISTS(
                         SELECT 1 FROM nas_links WHERE storage_id=?7 AND deleted_at IS NULL))",
                    fields,
                )?;
                if count == 0 {
                    return Err(Error::Invalid("更换存储地址前请先解除订阅关联".into()));
                }
                Ok(id)
            } else {
                db.execute(
                    "INSERT INTO nas_storages(name,kind,address,username,password,directory,id)
                     VALUES(?,?,?,?,?,?,?)",
                    fields,
                )?;
                Ok(db.last_insert_rowid())
            }
        })
    }
    fn delete_storage(&self, id: i64) -> Result<(), Error> {
        self.with_connection(|db| {
            let changed = db.execute(
                "UPDATE nas_storages SET password='',deleted_at=CURRENT_TIMESTAMP,updated_at=CURRENT_TIMESTAMP
                 WHERE id=?1 AND deleted_at IS NULL
                 AND NOT EXISTS(SELECT 1 FROM nas_links WHERE storage_id=?1 AND deleted_at IS NULL)",
                [id],
            )?;
            if changed == 0 {
                return Err(Error::Invalid("存储不存在或仍有关联的剧集".into()));
            }
            Ok(())
        })
    }
    fn nas_link(&self, id: i64) -> Result<Option<NasLink>, Error> {
        self.with_connection(|db| link(db, id))
    }
    fn unlink_nas(&self, id: i64) -> Result<(), Error> {
        self.with_connection(|db| {
            let tx = db.transaction()?;
            detach(&tx, id)?;
            tx.commit()?;
            Ok(())
        })
    }
    fn enqueue(&self, id: i64, input: &Bind, binding: bool, batch: Batch) -> Result<usize, Error> {
        self.with_connection(|db| {
            let tx = db.transaction()?;
            let current = link(&tx, id)?;
            let same = current.as_ref().filter(|l| {
                l.storage_id == input.storage_id && l.directory == input.directory
            });
            let key = if let Some(l) = same {
                if binding && l.enabled != input.enabled {
                    tx.execute(
                        "UPDATE nas_links SET enabled=?,after_episode=?,updated_at=CURRENT_TIMESTAMP WHERE id=?",
                        params![input.enabled, batch.after_episode, l.id],
                    )?;
                }
                l.id
            } else if binding {
                if current.is_some() {
                    detach(&tx, id)?;
                }
                tx.execute(
                    "INSERT INTO nas_links(subscription_id,storage_id,directory,enabled,after_episode)
                     SELECT ?,id,?,?,? FROM nas_storages WHERE id=? AND deleted_at IS NULL",
                    params![id, input.directory, input.enabled, batch.after_episode, input.storage_id],
                )?;
                if tx.changes() == 0 {
                    return Err(Error::Invalid("存储不存在".into()));
                }
                tx.last_insert_rowid()
            } else {
                return Err(Error::Invalid("存储关联已变化，请刷新后重试".into()));
            };
            tx.execute(
                "UPDATE nas_links SET latest=?,updated_at=CURRENT_TIMESTAMP WHERE id=?",
                params![batch.latest, key],
            )?;
            let mut count = 0;
            for (n, file) in batch.files {
                count += insert(&tx, key, n, &file)?;
            }
            tx.commit()?;
            Ok(count)
        })
    }
    fn downloads(&self, id: Option<i64>) -> Result<Vec<Download>, Error> {
        self.with_connection(|db| {
            Ok(db
                .prepare(&format!(
                    "{JOBS} WHERE (?1 IS NULL OR (l.subscription_id=?1 AND l.deleted_at IS NULL))
             ORDER BY d.state IN (?2,?3,?4,?5) DESC,d.state=?2 DESC,d.id DESC LIMIT 500"
                ))?
                .query_map(params![id, RUNNING, WAITING, FAILED, PAUSED], job_row)?
                .collect::<rusqlite::Result<_>>()?)
        })
    }
    fn control(&self, id: i64, action: &str) -> Result<(), Error> {
        let (state, from, alt) = match action {
            "pause" => (PAUSED, WAITING, RUNNING),
            "resume" => (WAITING, PAUSED, FAILED),
            _ => return Err(Error::Invalid("无效的下载操作".into())),
        };
        self.with_connection(|db| {
            if db.execute(
                "UPDATE nas_downloads SET state=?,attempts=0,retry_at=NULL,message='',
                 updated_at=CURRENT_TIMESTAMP WHERE id=? AND state IN (?,?)",
                params![state, id, from, alt],
            )? == 0
            {
                return Err(Error::Invalid("任务状态已改变，请刷新".into()));
            }
            Ok(())
        })
    }
    fn claim(&self) -> Result<Option<Download>, Error> {
        self.with_connection(|db| {
            let tx = db.transaction()?;
            let sql = format!(
                "{JOBS} WHERE d.state=? AND (retry_at IS NULL OR retry_at<=CURRENT_TIMESTAMP)
                 AND l.deleted_at IS NULL ORDER BY d.id LIMIT 1"
            );
            let job = tx.query_row(&sql, [WAITING], job_row).optional()?;
            if let Some(j) = &job {
                tx.execute(
                    "UPDATE nas_downloads SET state=?,transferred=0,attempts=attempts+1,
                     message='',retry_at=NULL,updated_at=CURRENT_TIMESTAMP WHERE id=?",
                    params![RUNNING, j.id],
                )?;
            }
            tx.commit()?;
            Ok(job)
        })
    }
    fn progress(&self, id: i64, done: u64) -> Result<bool, Error> {
        self.with_connection(|db| {
            Ok(db.execute(
                "UPDATE nas_downloads SET transferred=?,updated_at=CURRENT_TIMESTAMP
                 WHERE id=? AND state=?",
                params![done, id, RUNNING],
            )? == 1)
        })
    }
    fn finish(&self, job: &Download, result: Result<u64, Error>) -> Result<(), Error> {
        let (state, bytes, reason) = match result {
            Ok(bytes) => (DONE, Some(bytes), String::new()),
            Err(e) => {
                let retry = matches!(e, Error::External(_)) && job.attempts < 3;
                (if retry { WAITING } else { FAILED }, None, e.to_string())
            }
        };
        self.with_connection(|db| {
            let tx = db.transaction()?;
            let updated = tx.execute(
                "UPDATE nas_downloads SET state=?1,transferred=coalesce(?2,transferred),
                 size=coalesce(size,?2),message=?3,
                 retry_at=CASE WHEN ?1=?4 THEN datetime('now','+60 seconds') END,
                 updated_at=CURRENT_TIMESTAMP WHERE id=?5 AND state=?6",
                params![state, bytes, reason, WAITING, job.id, RUNNING],
            )?;
            if updated == 1 && state == DONE {
                tx.execute(
                    "UPDATE nas_links SET latest=max(coalesce(latest,0),?),
                     updated_at=CURRENT_TIMESTAMP WHERE id=?",
                    params![job.episode, job.link_id],
                )?;
            }
            tx.commit()?;
            Ok(())
        })
    }
}
