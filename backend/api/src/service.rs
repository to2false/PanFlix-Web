pub mod nas;
use crate::biz::*;
use axum::{
    Json,
    extract::{Path, Query, State},
    http::StatusCode,
    response::{IntoResponse, Response},
};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::{
    collections::{BTreeMap, HashSet},
    num::NonZeroU32,
    sync::Arc,
};
use tokio::sync::Mutex;

pub type App = Arc<Application>;
pub struct Application {
    pub repo: Arc<dyn Repository>,
    pub connect: fn(Settings) -> Result<Arc<dyn Remote>, Error>,
    pub checks: Mutex<()>,
}
impl Application {
    fn remote(&self) -> Result<Arc<dyn Remote>, Error> {
        (self.connect)(self.repo.settings()?)
    }
    pub async fn run(&self, id: Option<i64>, scheduled: bool) -> Result<Vec<Task>, Error> {
        // A single worker handles both entry points. Read progress only when it is our turn.
        let _worker = self.checks.lock().await;
        let settings = self.repo.settings()?;
        let remote = (self.connect)(settings.clone())?;
        let mut tasks = vec![];
        let entries = self.repo.list()?;
        for entry in entries {
            if let Some(wanted) = id {
                if wanted != entry.id {
                    continue;
                }
            } else if !entry.subscription.enabled {
                continue;
            }
            entry.subscription.require_directory()?;
            let now = chrono::Utc::now();
            let plan = entry.plan(now, settings.interval_minutes);
            if scheduled && plan.as_ref().is_none_or(|p| p.next_check > now) {
                continue;
            }
            let mut task = Task::check(
                remote.as_ref(),
                &settings,
                entry.subscription,
                entry.progress,
                if scheduled {
                    Trigger::Scheduled
                } else {
                    Trigger::Manual
                },
            )
            .await;
            task.summary.window_start = plan.and_then(|p| p.window_start);
            if scheduled
                && let Some(start) = task.summary.window_start
                && let Some(progress) = &task.progress
                && !progress.complete
                && progress.missing.is_empty()
                && !progress.caught_up_since(start)
            {
                task.summary.status = "等待播出信息".into();
            }
            self.repo.record(entry.id, &task)?;
            tasks.push(task);
        }
        if id.is_some() && tasks.is_empty() {
            return Err(Error::Missing);
        }
        Ok(tasks)
    }
}
impl IntoResponse for Error {
    fn into_response(self) -> Response {
        let status = match self {
            Error::Invalid(_) => StatusCode::UNPROCESSABLE_ENTITY,
            Error::Duplicate => StatusCode::CONFLICT,
            Error::Missing => StatusCode::NOT_FOUND,
            Error::Storage => StatusCode::INTERNAL_SERVER_ERROR,
            Error::External(_) | Error::TransferRejected(_) => StatusCode::BAD_GATEWAY,
        };
        (status, self.to_string()).into_response()
    }
}

pub async fn list(State(app): State<App>) -> Result<Json<Vec<Entry>>, Error> {
    Ok(Json(app.repo.list()?))
}

#[derive(Serialize)]
pub struct LibraryProgress {
    latest: Option<u32>,
    next: Option<chrono::NaiveDate>,
    saved: usize,
    latest_saved: Option<u32>,
    missing: usize,
    complete: bool,
}

#[derive(Serialize)]
pub struct LibraryItem {
    #[serde(flatten)]
    entry: Entry<LibraryProgress>,
    plan: Option<Plan>,
}

pub async fn library(State(app): State<App>) -> Result<Json<Vec<LibraryItem>>, Error> {
    let default = app.repo.settings()?.interval_minutes;
    let now = chrono::Utc::now();
    let items = app
        .repo
        .list()?
        .into_iter()
        .map(|item| {
            let plan = item.plan(now, default);
            let progress = item.progress.map(|p| LibraryProgress {
                latest: p.latest,
                next: p.next,
                saved: p.files.len(),
                latest_saved: p.latest_saved(),
                missing: p.missing.len(),
                complete: p.complete,
            });
            LibraryItem {
                plan,
                entry: Entry {
                    id: item.id,
                    subscription: item.subscription,
                    last: item.last,
                    progress,
                },
            }
        })
        .collect();
    Ok(Json(items))
}

pub async fn episode_progress(
    State(app): State<App>,
    Path(id): Path<i64>,
) -> Result<Json<EpisodeProgress>, Error> {
    Ok(Json(app.repo.episode_progress(id)?))
}
pub async fn refresh(State(app): State<App>, Path(id): Path<i64>) -> Result<StatusCode, Error> {
    scan_directory(app, id, None).await
}

pub async fn link_directory(
    State(app): State<App>,
    Path(id): Path<i64>,
    Json(folder): Json<Folder>,
) -> Result<StatusCode, Error> {
    scan_directory(app, id, Some(folder.path)).await
}

pub async fn unlink_directory(
    State(app): State<App>,
    Path(id): Path<i64>,
) -> Result<StatusCode, Error> {
    let _worker = app.checks.lock().await;
    app.repo.set_directory(id, None)?;
    Ok(StatusCode::NO_CONTENT)
}

async fn scan_directory(app: App, id: i64, path: Option<String>) -> Result<StatusCode, Error> {
    let _worker = app.checks.lock().await;
    let mut entry = app
        .repo
        .list()?
        .into_iter()
        .find(|e| e.id == id)
        .ok_or(Error::Missing)?;
    if let Some(path) = path
        && entry.subscription.directory.as_deref() != Some(path.trim())
    {
        entry.subscription.directory = Some(path);
        entry.progress = None;
    }
    let settings = app.repo.settings()?;
    let remote = (app.connect)(settings.clone())?;
    let scan = entry
        .subscription
        .scan(remote.as_ref(), &settings, entry.progress)
        .await?;
    app.repo.set_directory(
        id,
        Some((entry.subscription.require_directory()?, &scan.progress)),
    )?;
    Ok(StatusCode::NO_CONTENT)
}

pub async fn save(
    State(app): State<App>,
    id: Option<Path<i64>>,
    Json(mut input): Json<Subscription>,
) -> Result<Json<i64>, Error> {
    input.validate()?;
    let _worker = app.checks.lock().await;
    Ok(Json(app.repo.save(id.map(|p| p.0), &input)?))
}
pub async fn delete(State(app): State<App>, Path(id): Path<i64>) -> Result<StatusCode, Error> {
    let _worker = app.checks.lock().await;
    app.repo.delete(id)?;
    Ok(StatusCode::NO_CONTENT)
}
pub async fn preview(
    State(app): State<App>,
    Json(mut snapshot): Json<Snapshot>,
) -> Result<Json<Preview>, Error> {
    if snapshot.subscription.use_defaults {
        let defaults = app.repo.settings()?;
        snapshot.subscription.filter = defaults.filter;
        snapshot.subscription.template = defaults.template;
    }
    Ok(Json(snapshot.preview(
        chrono::Utc::now().with_timezone(&beijing()).date_naive(),
    )?))
}
pub async fn live(
    State(app): State<App>,
    Json(input): Json<Subscription>,
) -> Result<Json<Task>, Error> {
    input.require_directory()?;
    let settings = app.repo.settings()?;
    let remote = (app.connect)(settings.clone())?;
    Ok(Json(
        Task::check(remote.as_ref(), &settings, input, None, Trigger::Preview).await,
    ))
}

#[derive(Deserialize)]
pub struct TaskQuery {
    id: Option<i64>,
}
pub async fn check(
    State(app): State<App>,
    Query(q): Query<TaskQuery>,
) -> Result<Json<Vec<Task>>, Error> {
    let tasks = tokio::spawn(async move { app.run(q.id, false).await })
        .await
        .map_err(|_| Error::External("检查任务中断".into()))??;
    Ok(Json(tasks))
}
pub async fn history(
    State(app): State<App>,
    Query(q): Query<TaskQuery>,
) -> Result<Json<Vec<Task>>, Error> {
    Ok(Json(app.repo.history(q.id)?))
}
pub async fn settings(State(app): State<App>) -> Result<Json<Value>, Error> {
    let s = app.repo.settings()?;
    Ok(Json(
        json!({"has_tmdb":!s.tmdb.is_empty(),"has_cookie":!s.cookie.is_empty(),"has_proxy":!s.proxy.is_empty(),
        "channels":s.channels,"telegram":s.telegram,"directory":s.directory,"filter":s.filter,
        "template":s.template,"interval_minutes":s.interval_minutes}),
    ))
}
#[derive(Deserialize)]
pub struct ConfigInput {
    #[serde(flatten)]
    settings: Settings,
    #[serde(default)]
    clear: Vec<String>,
}
pub async fn configure(
    State(app): State<App>,
    Json(input): Json<ConfigInput>,
) -> Result<StatusCode, Error> {
    let old = app.repo.settings()?;
    let mut s = input.settings;
    for (name, field, stored) in [
        ("tmdb", &mut s.tmdb, old.tmdb),
        ("cookie", &mut s.cookie, old.cookie),
        ("proxy", &mut s.proxy, old.proxy),
    ] {
        *field = if input.clear.iter().any(|key| key == name) {
            String::new()
        } else if field.trim().is_empty() {
            stored
        } else {
            field.trim().into()
        };
    }
    s.validate()?;
    (app.connect)(s.clone())?;
    app.repo.configure(&s)?;
    Ok(StatusCode::NO_CONTENT)
}
pub async fn test_channel(
    State(app): State<App>,
    Path(id): Path<String>,
) -> Result<StatusCode, Error> {
    let mut settings = app.repo.settings()?;
    settings.channels.retain(|c| c.id == id);
    let channel = settings
        .channels
        .first_mut()
        .ok_or_else(|| Error::Invalid("频道尚未保存".into()))?;
    // An explicit connection test may probe a disabled channel without changing its saved state.
    channel.enabled = true;
    settings.telegram = true;
    (app.connect)(settings)?.search("").await?;
    Ok(StatusCode::NO_CONTENT)
}

pub async fn test(State(app): State<App>, Path(kind): Path<String>) -> Result<Json<Value>, Error> {
    let remote = app.remote()?;
    let warnings = match kind.as_str() {
        "tmdb" => {
            remote.shows("TV").await?;
            vec![]
        }
        "quark" => {
            remote.directory("/").await?;
            vec![]
        }
        "telegram" => remote.search("").await?.warnings,
        _ => return Err(Error::Missing),
    };
    Ok(Json(json!({"warnings":warnings})))
}
#[derive(Deserialize)]
pub struct Keyword {
    q: String,
}
impl Keyword {
    fn value(&self) -> Result<&str, Error> {
        let value = self.q.trim();
        if value.is_empty() {
            return Err(Error::Invalid("请填写关键词".into()));
        }
        Ok(value)
    }
}
pub async fn shows(
    State(app): State<App>,
    Query(q): Query<Keyword>,
) -> Result<Json<Vec<Show>>, Error> {
    Ok(Json(app.remote()?.shows(q.value()?).await?))
}
pub async fn series(
    State(app): State<App>,
    Path(id): Path<NonZeroU32>,
) -> Result<Json<Series>, Error> {
    Ok(Json(app.remote()?.series(id).await?))
}
pub async fn season(
    State(app): State<App>,
    Path((id, num)): Path<(NonZeroU32, u16)>,
) -> Result<Json<Season>, Error> {
    Ok(Json(app.remote()?.season(id, num).await?))
}
#[derive(Deserialize)]
pub struct Search {
    #[serde(flatten)]
    keyword: Keyword,
    channel: Option<String>,
    before: Option<u64>,
}
pub async fn search(
    State(app): State<App>,
    Query(q): Query<Search>,
) -> Result<Json<Results>, Error> {
    Ok(Json(
        app.remote()?
            .search_page(q.keyword.value()?, q.channel.as_deref(), q.before)
            .await?,
    ))
}
#[derive(Deserialize)]
pub struct Folder {
    path: String,
}
pub async fn directory(
    State(app): State<App>,
    Query(q): Query<Folder>,
) -> Result<Json<Directory>, Error> {
    Ok(Json(app.remote()?.directory(&q.path).await?))
}
#[derive(Deserialize)]
pub struct Browse {
    #[serde(flatten)]
    link: Link,
    folder: String,
    page: NonZeroU32,
}
pub async fn files(
    State(app): State<App>,
    Json(input): Json<Browse>,
) -> Result<Json<FilePage>, Error> {
    let remote = app.remote()?;
    let share = remote.open_share(&input.link).await?;
    Ok(Json(
        remote.share_page(&share, &input.folder, input.page).await?,
    ))
}
#[derive(Deserialize)]
struct Selection {
    fid: String,
    folder: String,
    page: NonZeroU32,
}
#[derive(Deserialize)]
pub struct Manual {
    link: Link,
    directory: String,
    files: Vec<Selection>,
}
pub async fn transfer(
    State(app): State<App>,
    Json(input): Json<Manual>,
) -> Result<Json<Value>, Error> {
    if input.files.is_empty() {
        return Err(Error::Invalid("请选择文件".into()));
    }
    let mut pages = BTreeMap::new();
    let mut seen = HashSet::new();
    for file in &input.files {
        if !seen.insert(&file.fid) {
            return Err(Error::Invalid("请勿重复选择文件".into()));
        }
        pages
            .entry((&file.folder, file.page))
            .or_insert_with(HashSet::new)
            .insert(&file.fid);
    }
    let _worker = app.checks.lock().await;
    let remote = app.remote()?;
    let dest = remote.directory(&input.directory).await?;
    let mut shared = remote.open_share(&input.link).await?;
    // Read fresh transfer tokens only from the pages containing selected files.
    for ((folder, page), ids) in pages {
        let listing = remote.share_page(&shared, folder, page).await?;
        shared.files.extend(
            listing
                .files
                .into_iter()
                .filter(|f| !f.dir && ids.contains(&f.fid)),
        );
    }
    if shared.files.len() != input.files.len() {
        return Err(Error::Invalid("分享已变化，请重新选择文件".into()));
    }
    let files: Vec<_> = shared.files.iter().collect();
    let outcomes = remote.transfer(&shared, &files, &dest.fid).await?;
    let saved = outcomes
        .iter()
        .filter(|o| matches!(o, TransferOutcome::Saved(_)))
        .count();
    Ok(Json(json!({"saved":saved,"total":files.len()})))
}
