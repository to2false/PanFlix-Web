use super::{App, TaskQuery};
use crate::{
    biz::{Entry, Error, Saved, nas::*},
    data::storage::{Listing, Meter, Target},
};
use axum::{
    Json, Router,
    extract::{Path, Query, State},
    http::StatusCode,
    routing::{delete, get, post},
};
use serde::Deserialize;
use std::{
    collections::{BTreeMap, BTreeSet},
    sync::atomic::Ordering,
    time::Duration,
};

pub fn routes() -> Router<App> {
    Router::new()
        .route("/api/nas/storages", get(storages).post(save))
        .route("/api/nas/storages/{id}", delete(remove))
        .route("/api/nas/browse", post(browse))
        .route("/api/nas/downloads", get(jobs))
        .route("/api/nas/downloads/{id}/{action}", post(control))
        .route(
            "/api/subscriptions/{id}/nas",
            get(link).put(bind).delete(unlink),
        )
        .route("/api/subscriptions/{id}/nas/files", get(files))
        .route("/api/subscriptions/{id}/nas/sync", post(sync))
}

async fn storages(State(app): State<App>) -> Result<Json<Vec<Storage>>, Error> {
    Ok(Json(app.repo.storages()?))
}
async fn save(
    State(app): State<App>,
    Json(mut storage): Json<Storage>,
) -> Result<Json<i64>, Error> {
    storage.validate(app.repo.as_ref())?;
    Ok(Json(app.repo.save_storage(&storage)?))
}
async fn remove(State(app): State<App>, Path(id): Path<i64>) -> Result<StatusCode, Error> {
    app.repo.delete_storage(id)?;
    Ok(StatusCode::NO_CONTENT)
}

async fn list(storage: &Storage, path: &str) -> Result<Listing, Error> {
    let target = Target::connect(storage).await?;
    let result = target.list(path).await;
    target.close().await;
    result
}
#[derive(Deserialize)]
struct Browse {
    storage: Storage,
    path: String,
}
async fn browse(
    State(app): State<App>,
    Json(mut q): Json<Browse>,
) -> Result<Json<Vec<String>>, Error> {
    q.storage.validate(app.repo.as_ref())?;
    let listing = list(&q.storage, &folder(&q.path)?).await?;
    Ok(Json(
        listing
            .into_iter()
            .filter_map(|(name, size)| size.is_none().then_some(name))
            .collect(),
    ))
}

async fn link(State(app): State<App>, Path(id): Path<i64>) -> Result<Json<Option<NasLink>>, Error> {
    Ok(Json(app.repo.nas_link(id)?))
}
async fn unlink(State(app): State<App>, Path(id): Path<i64>) -> Result<StatusCode, Error> {
    app.repo.unlink_nas(id)?;
    Ok(StatusCode::NO_CONTENT)
}
fn subscription(app: &App, id: i64) -> Result<Entry, Error> {
    app.repo
        .list()?
        .into_iter()
        .find(|e| e.id == id)
        .ok_or(Error::Missing)
}
async fn source_files(app: &App, entry: &mut Entry) -> Result<BTreeMap<u32, Saved>, Error> {
    let sub = &mut entry.subscription;
    let settings = app.repo.settings()?;
    let rules = sub.rules(&settings)?;
    let remote = (app.connect)(settings)?;
    let directory = remote.directory(sub.require_directory()?).await?;
    let mut files = BTreeMap::new();
    for f in directory.files.into_iter().filter(|f| !f.dir) {
        if let Some(n) = rules.identify(&f.name, true) {
            files.insert(
                n,
                Saved {
                    fid: Some(f.fid),
                    name: f.name,
                    source: None,
                    size: f.size,
                },
            );
        }
    }
    Ok(files)
}
async fn files(
    State(app): State<App>,
    Path(id): Path<i64>,
) -> Result<Json<BTreeMap<u32, Saved>>, Error> {
    Ok(Json(
        source_files(&app, &mut subscription(&app, id)?).await?,
    ))
}
async fn bind(
    State(app): State<App>,
    Path(id): Path<i64>,
    Json(mut input): Json<Bind>,
) -> Result<Json<usize>, Error> {
    input.directory = folder(&input.directory)?;
    enqueue(app, id, &input, true).await
}
async fn sync(
    State(app): State<App>,
    Path(id): Path<i64>,
    Json(choice): Json<SyncChoice>,
) -> Result<Json<usize>, Error> {
    let link = app
        .repo
        .nas_link(id)?
        .ok_or_else(|| Error::Invalid("请先关联 NAS".into()))?;
    let input = Bind {
        storage_id: link.storage_id,
        directory: link.directory,
        enabled: link.enabled,
        choice,
    };
    enqueue(app, id, &input, false).await
}
async fn enqueue(app: App, id: i64, input: &Bind, binding: bool) -> Result<Json<usize>, Error> {
    let mut entry = subscription(&app, id)?;
    let storage = app.repo.storage(input.storage_id)?;
    let mut files = source_files(&app, &mut entry).await?;
    let after_episode = files.keys().next_back().copied().unwrap_or(0);
    let rules = entry.subscription.validate()?;
    let listing = list(&storage, &input.directory).await?;
    let existing = listing
        .iter()
        .filter_map(|(name, size)| {
            let n = rules.identify(name, true)?;
            let bytes = (*size).filter(|s| *s > 0)?;
            if let Some(file) = files.get(&n)
                && file.name == *name
                && file.size != Some(bytes)
            {
                return None;
            }
            Some(n)
        })
        .collect::<BTreeSet<_>>();
    match input.choice.mode {
        Selection::New => files.clear(),
        Selection::Missing => files.retain(|n, _| !existing.contains(n)),
        Selection::Selected => {
            let selected = input
                .choice
                .episodes
                .iter()
                .copied()
                .collect::<BTreeSet<_>>();
            if selected.is_empty() || selected.iter().any(|n| !files.contains_key(n)) {
                return Err(Error::Invalid("请选择仍在夸克目录中的剧集".into()));
            }
            files.retain(|n, _| selected.contains(n));
        }
    }
    files.retain(|_, f| f.size.is_none() || listing.get(&f.name) != Some(&f.size));
    let batch = Batch {
        latest: existing.last().copied(),
        after_episode,
        files,
    };
    let _worker = app.checks.lock().await;
    let current = subscription(&app, id)?.subscription;
    let source = entry.subscription;
    if current.directory != source.directory
        || current.tmdb_id != source.tmdb_id
        || current.season != source.season
    {
        return Err(Error::Invalid("关联目录已变化，请刷新后重试".into()));
    }
    Ok(Json(app.repo.enqueue(id, input, binding, batch)?))
}
async fn jobs(
    State(app): State<App>,
    Query(query): Query<TaskQuery>,
) -> Result<Json<Vec<Download>>, Error> {
    Ok(Json(app.repo.downloads(query.id)?))
}
async fn control(
    State(app): State<App>,
    Path((id, action)): Path<(i64, String)>,
) -> Result<StatusCode, Error> {
    app.repo.control(id, &action)?;
    Ok(StatusCode::NO_CONTENT)
}

async fn run_download(app: &App, job: &Download) -> Result<u64, Error> {
    let remote = app.remote()?;
    let storage = app.repo.storage(job.storage_id)?;
    let target = Target::connect(&storage).await?;
    let meter = Meter::default();
    let result = {
        let download = remote.download(&job.fid, job.size, app.repo.as_ref());
        let mut transfer = Box::pin(target.copy(download, job, meter.clone()));
        let mut tick = tokio::time::interval(Duration::from_secs(1));
        let mut previous = 0;
        let mut idle = 0;
        loop {
            tokio::select! {
                res = &mut transfer => break res,
                _ = tick.tick() => {
                    let done = meter.load(Ordering::Relaxed);
                    match app.repo.progress(job.id, done) {
                        Ok(true) => {}
                        Ok(false) => break Err(Error::Invalid("下载已停止".into())),
                        Err(error) => break Err(error),
                    }
                    idle = if done == previous { idle + 1 } else { 0 };
                    previous = done;
                    if idle > 120 {
                        break Err(Error::External("传输超时".into()))
                    }
                }
            }
        }
    };
    target.close().await;
    result
}

pub async fn worker(app: App) {
    loop {
        match app.repo.claim() {
            Ok(Some(job)) => {
                let result = run_download(&app, &job).await;
                if let Err(e) = app.repo.finish(&job, result) {
                    eprintln!("下载状态保存失败 · {e}")
                }
                continue;
            }
            Err(e) => eprintln!("读取下载队列失败 · {e}"),
            Ok(None) => {}
        }
        tokio::time::sleep(Duration::from_secs(2)).await;
    }
}
