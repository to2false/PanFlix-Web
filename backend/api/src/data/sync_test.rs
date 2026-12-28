use super::Clients;
use crate::{biz::*, data::Store};
use axum::{
    Json, Router,
    extract::Query,
    routing::{get, post},
};
use serde_json::{Value, json};
use std::{
    collections::HashMap,
    sync::{Arc, Mutex},
};

fn local_clients(settings: Settings) -> Result<Arc<dyn Remote>, Error> {
    let mut remote = Clients::new(settings)?;
    remote.tmdb_url = remote.settings.tmdb.clone();
    remote.quark_url = remote.tmdb_url.clone();
    remote.quark_download_url = format!("{}/file/download", remote.tmdb_url);
    remote.telegram_url = remote.tmdb_url.clone();
    Ok(Arc::new(remote))
}

#[tokio::test]
async fn scheduled_window_survives_restart_and_manual_check_ignores_window() {
    use chrono::{Datelike, Duration, Utc};
    let api = Router::new()
        .route(
            "/tv/1",
            get(|| async { Json(json!({"status":"Returning Series","seasons":[]})) }),
        )
        .route(
            "/tv/1/season/1",
            get(|| async {
                Json(json!({"episodes":[
                    {"episode_number":172,"air_date":"2020-01-01"}
                ]}))
            }),
        )
        .route(
            "/file/sort",
            get(|| async {
                Json(json!({"code":0,"data":{"list":[
                    {"fid":"172","file_name":"仙逆.S01E172.mp4","dir":false}
                ]}}))
            }),
        );
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let base = format!("http://{}", listener.local_addr().unwrap());
    let server = tokio::spawn(async move { axum::serve(listener, api).await.unwrap() });
    let dir = tempfile::tempdir().unwrap();
    let open = || crate::service::Application {
        repo: Arc::new(Store::open(dir.path().join("schedule.db")).unwrap()),
        checks: Default::default(),
        connect: local_clients,
    };
    let app = open();
    app.repo
        .configure(&Settings {
            tmdb: base,
            cookie: "fixture=1".into(),
            ..Default::default()
        })
        .unwrap();
    let now = Utc::now().with_timezone(&beijing());
    let subscription = |start: chrono::DateTime<chrono::FixedOffset>| {
        serde_json::from_value(json!({
            "tmdb_id":1,"title":"仙逆","season":1,"keyword":"仙逆","directory":"/","start":1,"enabled":true,
            "window":{"days":[start.weekday().number_from_monday()],"start":start.format("%H:%M").to_string(),
            "end":(start+Duration::hours(1)).format("%H:%M").to_string(),"interval_minutes":5}
        })).unwrap()
    };
    let id = app
        .repo
        .save(None, &subscription(now - Duration::minutes(2)))
        .unwrap();
    let tasks = app.run(None, true).await.unwrap();
    assert_eq!(tasks.len(), 1);
    assert_eq!(tasks[0].summary.status, "等待播出信息");
    assert!(tasks[0].searched.is_none());
    drop(app);
    let app = open();
    assert!(app.run(None, true).await.unwrap().is_empty());
    app.repo
        .save(Some(id), &subscription(now + Duration::hours(2)))
        .unwrap();
    assert!(app.run(None, true).await.unwrap().is_empty());
    let tasks = app.run(Some(id), false).await.unwrap();
    assert_eq!(tasks[0].summary.status, "已追平");
    assert!(tasks[0].summary.window_start.is_none());
    assert_eq!(app.repo.history(Some(id)).unwrap().len(), 2);
    server.abort();
}

#[tokio::test]
async fn telegram_search_runs_enabled_channels_in_parallel() {
    let calls = Arc::new(Mutex::new(Vec::new()));
    let seen = calls.clone();
    let ready = Arc::new(tokio::sync::Barrier::new(2));
    let api = Router::new().route(
        "/{id}",
        get(
            move |axum::extract::Path(id): axum::extract::Path<String>,
                  Query(q): Query<HashMap<String, String>>| async move {
                let before = q.get("before").cloned().unwrap_or_default();
                seen.lock().unwrap().push(format!("{id}/{before}"));
                if id == "offline" {
                    return "unavailable".to_string();
                }
                if !before.is_empty() {
                    return r#"<div class="tgme_channel_history"></div>"#.to_string();
                }
                // Neither successful channel can respond until both requests have arrived.
                ready.wait().await;
                format!(
                    r#"<div class="tgme_widget_message" data-post="{id}/42">
                <div class="tgme_widget_message_text">剧<br>https://pan.quark.cn/s/shared</div>
                <time datetime="2025-01-01T12:00:00+00:00"></time></div>"#
                )
            },
        ),
    );
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let base = format!("http://{}", listener.local_addr().unwrap());
    let server = tokio::spawn(async move { axum::serve(listener, api).await.unwrap() });
    let mut settings: Settings = serde_json::from_value(json!({
        "channels":["legacy","offline", {"id":"https://t.me/News/","name":"新闻","enabled":false},
                    {"id":"@SHOW","name":"剧集","enabled":true}]
    }))
    .unwrap();
    settings.validate().unwrap();
    let mut client = Clients::new(settings).unwrap();
    client.telegram_url = base;
    for all_pages in [false, true] {
        let results = tokio::time::timeout(std::time::Duration::from_secs(3), async {
            if all_pages {
                client.search("剧").await
            } else {
                client.search_page("剧", None, None).await
            }
        })
        .await
        .expect("enabled channels must overlap")
        .unwrap();
        assert_eq!(results.resources.len(), 1);
        assert_eq!(results.resources[0].channel, "legacy");
        assert_eq!(results.warnings.len(), 1);
        assert!(results.warnings[0].contains("@offline"));
        let mut actual = std::mem::take(&mut *calls.lock().unwrap());
        actual.sort();
        if all_pages {
            assert_eq!(
                actual,
                ["legacy/", "legacy/42", "offline/", "show/", "show/42"]
            );
        } else {
            assert_eq!(actual, ["legacy/", "offline/", "show/"]);
        }
    }
    client.settings.telegram = false;
    assert!(client.search("剧").await.is_err());
    client.settings.telegram = true;
    client.settings.channels.retain(|c| c.id == "news");
    assert_eq!(client.settings.channels[0].name, "新闻");
    assert!(client.search("剧").await.is_err());
    assert!(calls.lock().unwrap().is_empty());
    server.abort();
}

#[tokio::test]
async fn preview_transfer_retry_and_stop() {
    let calls = Arc::new(Mutex::new(Vec::new()));
    let directory = calls.clone();
    let writes = calls.clone();
    let renames = calls.clone();
    let api=Router::new()
        .route("/tv/1",get(||async{Json(json!({"status":"Ended","seasons":[]}))}))
        .route("/tv/1/season/1",get(||async{Json(json!({"episodes":[
            {"episode_number":198,"air_date":"2020-01-01"},{"episode_number":199,"air_date":"2020-01-02"},
            {"episode_number":200,"air_date":"2020-01-03"}
        ]}))}))
        .route("/file/sort",get(move |Query(q):Query<HashMap<String,String>>, headers:axum::http::HeaderMap| {
            let saved = directory.lock().unwrap().iter().any(|s|s=="partial");
            async move {
                let list = match headers["cookie"].to_str().unwrap() {
                    "test=caught-up" => Some(json!([{"fid":"latest","file_name":"剧.S01E200.mp4","dir":false}])),
                    "test=unknown" => Some(json!([{"fid":"dir","file_name":"第一季","dir":true}])),
                    "test=empty" => Some(json!([])),
                    _ => None,
                };
                if let Some(list)=list {
                    return Json(json!({"code":0,"data":{"list":list}}));
                }
                let page=match q["_page"].as_str() {
                    "1"=>json!({"fid":"a","dir":false,"file_name":"说明.txt"}),
                    "2"=>json!({"fid":"b","dir":false,"file_name":"198.mp4","size":12345}),
                    _=>json!({"fid":"saved200","dir":false,"file_name":"剧.S01E200.mp4"}),
                };
                Json(json!({"code":0,"metadata":{"_total":if saved {3} else {2}},"data":{"list":[page]}}))
            }
        }))
        .route("/public",get(|Query(q):Query<HashMap<String,String>>|async move {
            assert_eq!(q["q"],"仙逆 & TV");
            if q.contains_key("before"){
                if q["before"] == "42" {
                    return r#"<div class="tgme_widget_message" data-post="public/41">
                    <div class="tgme_widget_message_text">名称：<b>仙逆</b> &amp; TV<br>提取码: AB12<a href="https://pan.quark.cn/s/backup">备用</a></div>
                    <time datetime="2025-01-01T12:00:00+00:00"></time></div>"#
                }
                assert_eq!(q["before"],"41");
                return r#"<div class="tgme_channel_history"></div>"#
            }
            r#"<div class="tgme_widget_message" data-post="public/43">
            <div class="tgme_widget_message_text">凡人修仙，逆风翻盘 &amp; TV<br>提取码: AB12<a href="https://pan.quark.cn/s/unrelated">链接</a></div>
            <time datetime="2025-01-03T12:00:00+00:00"></time></div>
            <div class="tgme_widget_message" data-post="public/42">
            <div class="tgme_widget_message_text">年番合集<br>收录：仙 逆&amp;tv<br>提取码: AB12<a href="https://pan.quark.cn/s/test">链接</a></div>
            <time datetime="2025-01-02T12:00:00+00:00"></time></div>"#
        }))
        .route("/share/sharepage/token",post(|Json(v):Json<Value>|async move{
            assert_eq!(v["passcode"],"AB12");
            Json(json!({"code":0,"data":{"stoken":"token"}}))
        }))
        .route("/share/sharepage/detail",get(|Query(q):Query<HashMap<String,String>>|async move{
            if q["pdir_fid"]=="0" {
                return Json(json!({"code":0,"data":{"list":[{"fid":"season","dir":true,"file_name":"第一季"}]}}))
            }
            assert_eq!(q["pdir_fid"],"season");
            Json(json!({"code":0,"data":{"list":[
            {"fid":"2","file_name":"S01E199.mp4","dir":false,"share_fid_token":"key"},
            {"fid":"3","file_name":"剧.S01E200.mp4","dir":false,"share_fid_token":"key200"}
        ]}}))}))
        .route("/share/sharepage/save",post(move |headers:axum::http::HeaderMap, Json(v):Json<Value>|async move{
            let mut log=writes.lock().unwrap();
            log.push(v["pwd_id"].as_str().unwrap().to_owned());
            if headers["cookie"] == "test=empty" {
                assert_eq!(v["fid_token_list"],json!(["key200"]));
                return Json(json!({"code":0,"data":{"task_id":"single"}}));
            }
            if log.iter().any(|s|s=="partial") {
                assert_eq!(v["fid_token_list"],json!(["key"]));
                return Json(json!({"code":0,"data":{"task_id":"single"}}));
            }
            assert_eq!(v["fid_token_list"],json!(["key","key200"]));
            match log.len() {
                1 | 2 => Json(json!({"code":404})),
                3 => Json(json!({"code":0,"data":{}})),
                _ => {
                    log.push("partial".to_owned());
                    Json(json!({"code":0,"data":{"task_id":"partial"}}))
                }
            }
        }))
        .route("/task",get(|Query(q):Query<HashMap<String,String>>|async move{
            let id=if q["task_id"]=="partial" {"saved200"} else {"saved"};
            Json(json!({"code":0,"data":{"status":2,"save_as":{"save_as_top_fids":[id]}}}))
        }))
        .route("/file/rename",post(move |Json(v):Json<Value>|async move{
            assert_eq!(v["fid"],"saved");
            renames.lock().unwrap().push(v["file_name"].as_str().unwrap().into());
            Json(json!({"code":0}))
        }));
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let base = format!("http://{}", listener.local_addr().unwrap());
    let server = tokio::spawn(async move { axum::serve(listener, api).await.unwrap() });
    let settings = Settings {
        tmdb: "test".into(),
        cookie: "test=1".into(),
        channels: vec![Channel {
            id: "public".into(),
            name: String::new(),
            enabled: true,
        }],
        ..Default::default()
    };
    let mut client = Clients::new(settings.clone()).unwrap();
    client.tmdb_url = base.clone();
    client.telegram_url = base.clone();
    client.quark_url = base.clone();
    let dir = tempfile::tempdir().unwrap();
    let db = Arc::new(Store::open(dir.path().join("history.db")).unwrap());
    let sub = || {
        serde_json::from_value(
            json!({"tmdb_id":1,"title":"剧","keyword":"仙逆 & TV","directory":"/",
        "season":1,"start":198,"enabled":true}),
        )
        .unwrap()
    };
    let id = db.save(None, &sub()).unwrap();
    client.settings.cookie = "test=caught-up".into();
    let caught_up = Task::check(&client, &settings, sub(), None, Trigger::Scheduled).await;
    assert!(caught_up.searched.is_none());
    let progress = caught_up.progress.unwrap();
    assert!(progress.complete && progress.missing.is_empty());
    client.settings.cookie = "test=unknown".into();
    let unknown = Task::check(&client, &settings, sub(), None, Trigger::Manual).await;
    assert!(unknown.summary.status.contains("未识别"));
    assert!(unknown.searched.is_none() && unknown.progress.is_none());
    client.settings.cookie = settings.cookie.clone();
    let preview = Task::check(&client, &settings, sub(), None, Trigger::Preview).await;
    assert_eq!(preview.searched, Some(2));
    assert_eq!(preview.matches.len(), 2, "{}", preview.summary.status);
    assert!(
        preview
            .matches
            .iter()
            .all(|m| m.share_url.ends_with("/test"))
    );
    assert!(calls.lock().unwrap().is_empty());

    let failed = Task::check(&client, &settings, sub(), None, Trigger::Scheduled).await;
    assert_eq!(failed.summary.status, "转存失败");
    assert_eq!(*calls.lock().unwrap(), ["test", "backup"]);
    db.record(id, &failed).unwrap();
    let prior = db.list().unwrap().pop().unwrap();
    assert!(prior.subscription.enabled);
    client.quark_url = format!("{base}/offline");
    let skipped = Task::check(
        &client,
        &settings,
        sub(),
        prior.progress,
        Trigger::Scheduled,
    )
    .await;
    assert!(skipped.searched.is_none());
    db.record(id, &skipped).unwrap();
    let detail = db.episode_progress(id).unwrap();
    assert!(detail.stale);
    let preserved = detail.progress;
    assert_eq!(preserved.files[&198].name, "198.mp4");
    assert!(preserved.missing.contains(&199));

    // Refresh after a failed check must not run another check or change its schedule.
    let app = crate::server::router(Arc::new(crate::service::Application {
        repo: db.clone(),
        checks: Default::default(),
        connect: local_clients,
    }));
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let url = format!(
        "http://{}/api/subscriptions/{id}/refresh",
        listener.local_addr().unwrap()
    );
    let endpoint = tokio::spawn(async move { axum::serve(listener, app).await.unwrap() });
    let mut config = Settings {
        tmdb: base.clone(),
        ..settings.clone()
    };
    db.configure(&config).unwrap();
    let refresh = || client.http.post(&url).send();
    assert_eq!(refresh().await.unwrap().status(), 204);
    let refreshed = db.episode_progress(id).unwrap();
    assert!(!refreshed.stale && refreshed.matches.is_empty() && refreshed.searched.is_none());
    assert_eq!(
        refreshed
            .progress
            .missing
            .iter()
            .copied()
            .collect::<Vec<_>>(),
        [199, 200]
    );
    let snapshot = serde_json::to_value(&refreshed.progress).unwrap();
    assert_eq!(snapshot["files"]["198"]["size"], 12345);
    assert!(snapshot["scanned_at"].is_string());
    assert_eq!(snapshot["recent"], json!([198]));
    config.cookie = "test=unknown".into();
    db.configure(&config).unwrap();
    assert_eq!(refresh().await.unwrap().status(), 422);
    let entry = db.list().unwrap().pop().unwrap();
    assert_eq!(serde_json::to_value(entry.progress).unwrap(), snapshot);
    assert_eq!(entry.last.unwrap().started, skipped.summary.started);
    assert!(entry.subscription.enabled);
    assert_eq!(db.history(Some(id)).unwrap().len(), 2);
    assert_eq!(*calls.lock().unwrap(), ["test", "backup"]);
    endpoint.abort();

    client.quark_url = base;
    let unknown = Task::check(&client, &settings, sub(), None, Trigger::Manual).await;
    assert_eq!(unknown.summary.status, "转存失败");
    assert_eq!(*calls.lock().unwrap(), ["test", "backup", "test"]);

    let task = Task::check(&client, &settings, sub(), Some(preserved), Trigger::Manual).await;
    let progress = task.progress.as_ref().unwrap();
    assert!(progress.complete);
    assert_eq!(
        progress.files[&199].source.as_deref(),
        Some("https://pan.quark.cn/s/backup")
    );
    assert!(task.matches[0].result.starts_with("转存失败"));
    assert_eq!(task.matches[1].result, "已转存");
    assert_eq!(task.matches[2].result, "已转存");
    // Linking at E198 must enqueue only successfully saved later episodes, even at the finale.
    use crate::biz::nas::*;
    let storage = db
        .save_storage(
            &serde_json::from_value(
                json!({"name":"test","kind":1,"address":"https://nas.example","directory":"/"}),
            )
            .unwrap(),
        )
        .unwrap();
    let binding: Bind = serde_json::from_value(
        json!({"storage_id":storage,"directory":"/","enabled":true,"mode":"new"}),
    )
    .unwrap();
    db.enqueue(
        id,
        &binding,
        true,
        Batch {
            latest: None,
            after_episode: 198,
            files: Default::default(),
        },
    )
    .unwrap();
    db.record(id, &task).unwrap();
    assert_eq!(db.downloads(Some(id)).unwrap().len(), 2);
    let a = db.claim().unwrap().unwrap();
    assert_eq!(
        (a.episode, a.fid.as_str(), a.name.as_str()),
        (199, "saved", "剧.S01E199.mp4")
    );
    let b = db.claim().unwrap().unwrap();
    assert_eq!(b.episode, 200);
    db.control(b.id, "pause").unwrap();
    let restored = Store::open(dir.path().join("history.db")).unwrap();
    let resumed = restored.claim().unwrap().unwrap();
    assert_eq!(resumed.id, a.id);
    restored
        .finish(&resumed, Err(Error::External("离线".into())))
        .unwrap();
    assert!(restored.claim().unwrap().is_none());
    assert!(
        restored
            .downloads(Some(id))
            .unwrap()
            .iter()
            .any(|j| j.id == a.id && j.retry_at.is_some())
    );
    restored.control(b.id, "resume").unwrap();
    assert_eq!(restored.claim().unwrap().unwrap().id, b.id);
    restored.finish(&b, Ok(9000)).unwrap();
    assert_eq!(restored.nas_link(id).unwrap().unwrap().latest, Some(200));
    assert!(restored.delete_storage(storage).is_err());
    restored.unlink_nas(id).unwrap();
    assert!(restored.claim().unwrap().is_none());
    assert!(restored.control(a.id, "resume").is_err());
    restored.delete_storage(storage).unwrap();
    let detail = db.episode_progress(id).unwrap();
    assert!(!detail.stale);
    assert_eq!(detail.matches.len(), task.matches.len());
    assert_eq!(detail.searched, Some(2));
    assert_eq!(
        serde_json::to_value(&detail.progress).unwrap()["recent"],
        json!([199, 200, 198])
    );
    assert!(!db.list().unwrap()[0].subscription.enabled);
    assert_eq!(db.history(Some(id)).unwrap().len(), 3);
    assert_eq!(
        *calls.lock().unwrap(),
        [
            "test",
            "backup",
            "test",
            "test",
            "partial",
            "backup",
            "剧.S01E199.mp4"
        ]
    );
    calls.lock().unwrap().clear();
    client.settings.cookie = "test=empty".into();
    let empty = Task::check(&client, &settings, sub(), None, Trigger::Scheduled).await;
    assert_eq!(*calls.lock().unwrap(), ["test"]);
    assert_eq!(empty.matches.len(), 1);
    assert_eq!(empty.matches[0].episode, 200);
    assert_eq!(empty.matches[0].result, "已转存");
    assert!(empty.progress.unwrap().complete);
    server.abort();
}

#[tokio::test]
async fn tmdb_web_without_credentials_and_api_with_credentials() {
    use axum::{http::HeaderMap, response::Redirect};
    let app = Router::new()
        .route("/search/tv", get(|Query(q): Query<HashMap<String,String>>, headers: HeaderMap| async move {
            assert_eq!(q["query"], "剧 & TV");
            assert_eq!(q["language"], "zh-CN");
            if q.contains_key("api_key") || headers.contains_key("authorization") {
                assert!(q.get("api_key").is_some_and(|v| v == "key") || headers["authorization"] == "Bearer read.token");
                return r#"{"results":[]}"#;
            }
            r#"<div id="tv_results"><div class="media-card-list"><div data-object-id="abc">
                <a href="/tv/42?language=zh-CN" data-media-type="tv"><h2><span>剧</span><span> (Drama)</span></h2></a>
                <span class="release_date">2025 年 01 月 02 日</span>
            </div></div></div>"#
        }))
        .route("/tv/42/season/1", get(|| async { Redirect::permanent("/tv/42-drama/season/1?language=zh-CN") }))
        .route("/tv/42-drama/season/1", get(|| async {
            r#"<h3 class="episode_sort"><span>2</span></h3><div class="episode_list">
              <div class="episode"><div class="episode_title">
                <h3><a data-season-number="1" data-episode-number="2">未定</a></h3>
                <span class="episode_type">本季大结局</span></div></div>
              <div class="episode"><div class="episode_title">
                <h3><a data-season-number="1" data-episode-number="1">开篇</a></h3>
                <span class="date">2025 年 01 月 02 日</span></div></div></div>"#
        }))
        .route("/tv/42/season/2", get(|| async { r#"<h3 class="episode_sort"><span>5</span></h3>"# }));
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let base = format!("http://{}", listener.local_addr().unwrap());
    let server = tokio::spawn(async move { axum::serve(listener, app).await.unwrap() });
    let mut client = Clients::new(Settings::default()).unwrap();
    client.tmdb_url = base.clone();
    let show = client.shows("剧 & TV").await.unwrap().pop().unwrap();
    assert_eq!(show.name, "剧");
    assert_eq!(show.original_name, "Drama");
    let season = client.season(show.id, 1).await.unwrap();
    assert!(season.ended);
    assert_eq!(
        season.episodes[0].air_date.unwrap().to_string(),
        "2025-01-02"
    );
    assert!(season.episodes[1].air_date.is_none());
    assert!(client.season(show.id, 2).await.is_err());
    for token in ["key", "read.token"] {
        let mut api = Clients::new(Settings {
            tmdb: token.into(),
            ..Default::default()
        })
        .unwrap();
        api.tmdb_url = base.clone();
        assert!(api.shows("剧 & TV").await.unwrap().is_empty());
    }
    server.abort();
}

#[tokio::test]
async fn manual_search_browse_and_transfer() {
    use crate::{server, service};
    let calls = Arc::new(Mutex::new(Vec::new()));
    let channels = calls.clone();
    let folders = calls.clone();
    let writes = calls.clone();
    let destination = calls.clone();
    let api = Router::new()
        .route("/{id}", get(move |
            axum::extract::Path(id): axum::extract::Path<String>,
            Query(q): Query<HashMap<String, String>>,
        | async move {
            let before = q.get("before").cloned().unwrap_or_default();
            channels.lock().unwrap().push(format!("{id}/{before}"));
            if q["q"] == "仙逆" {
                let message = |num, text| format!(r#"<div class="tgme_widget_message" data-post="{id}/{num}">
                    <div class="tgme_widget_message_text">{text}<br><a href="https://pan.quark.cn/s/{id}{num}">夸克</a></div>
                    <time datetime="2025-01-{num}T12:00:00+00:00"></time></div>"#);
                return match (id.as_str(), before.as_str()) {
                    ("show", "") => [
                        message(15, "凡人修仙：我靠小树苗逆仙途"),
                        message(14, "年番合集<br>包含《仙逆》"),
                        message(13, "名称：<b>仙</b><i>逆</i> 4K 更新至172集<br>描述：国漫"),
                    ].concat(),
                    ("show", "13") => message(12, "资源名称: 仙 逆 1080P"),
                    ("anime", "") => message(11, "修仙界里我最狂<br>逆风翻盘"),
                    ("anime", "11") => message(10, "名称：<br>仙逆 剧场版"),
                    _ => r#"<div class="tgme_channel_history"></div>"#.to_string(),
                };
            }
            let num = match before.as_str() {
                "" => 42,
                "42" => 40,
                _ => return r#"<div class="tgme_channel_history"></div>"#.to_owned(),
            };
            format!(r#"<div class="tgme_widget_message" data-post="{id}/{num}">
              <div class="tgme_widget_message_text">凡人修仙传 · 更新至第{num}集<br>年番合集 #国漫 #4K<br>https://pan.quark.cn/s/{id}{num}</div>
              <time datetime="2025-01-02T12:00:00+00:00"></time></div>"#)
        }))
        .route("/share/sharepage/token", post(|Json(v): Json<Value>| async move {
            if v["pwd_id"] == "show40" {
                return Json(json!({"code": 404}));
            }
            Json(json!({"code":0,"data":{"stoken":"secret"}}))
        }))
        .route("/share/sharepage/detail", get(move |Query(q): Query<HashMap<String, String>>| async move {
            let key = format!("{}/{}",q["pdir_fid"],q["_page"]);
            folders.lock().unwrap().push(key.clone());
            let list = match key.as_str() {
                "0/1" => vec![
                    json!({"fid":"a","file_name":"第一季","dir":true}),
                    json!({"fid":"b","file_name":"第二季","dir":true}),
                    json!({"fid":"c","file_name":"花絮","dir":true}),
                ],
                "a/1" => (1..=50).map(|n| json!({
                    "fid":n.to_string(), "file_name":format!("第{n}集.mp4"),
                    "size":1234567890, "dir":false, "share_fid_token":"private"
                })).collect(),
                "a/2" => vec![json!({"fid":"51","file_name":"第51集.mp4","dir":false,"share_fid_token":"key51"})],
                "b/1" => vec![json!({"fid":"52","file_name":"第52集.mp4","dir":false,"share_fid_token":"key52"})],
                _ => vec![]
            };
            let total = if q["pdir_fid"] == "a" { 51 } else { list.len() };
            Json(json!({"code":0,"data":{"list":list},"metadata":{"_total":total}}))
        }))
        .route("/file/sort", get(move || async move {
            let mut list = vec![];
            if destination.lock().unwrap().iter().any(|call| call.starts_with("save ")) {
                list = vec![
                    json!({"fid":"saved51","file_name":"第51集.mp4","dir":false}),
                    json!({"fid":"saved52","file_name":"第52集.mp4","dir":false}),
                ];
            }
            Json(json!({"code":0,"data":{"list":list}}))
        }))
        .route("/share/sharepage/save", post(move |Json(v): Json<Value>| async move {
            writes.lock().unwrap().push(format!("save {}", v["fid_token_list"]));
            Json(json!({"code":0,"data":{"task_id":"transfer"}}))
        }))
        .route("/task", get(|| async {
            Json(json!({"code":0,"data":{
                "status":2, "save_as":{"save_as_top_fids":["saved51","saved52"]}
            }}))
        }));
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let base = format!("http://{}", listener.local_addr().unwrap());
    let upstream = tokio::spawn(async move { axum::serve(listener, api).await.unwrap() });
    let dir = tempfile::tempdir().unwrap();
    let repo = Store::open(dir.path().join("manual.db")).unwrap();
    repo.configure(
        &serde_json::from_value(json!({
            "tmdb":base, "cookie":"test=1","channels":[
                {"id":"show","name":"夸克云盘综合资源","enabled":true},
                {"id":"anime","name":"盘酱酱Club","enabled":true},
                {"id":"off","name":"已停用","enabled":false}
            ]
        }))
        .unwrap(),
    )
    .unwrap();
    let app = server::router(Arc::new(service::Application {
        repo: Arc::new(repo),
        connect: |s| {
            let mut client = Clients::new(s)?;
            client.quark_url = client.settings.tmdb.clone();
            client.telegram_url = client.settings.tmdb.clone();
            Ok(Arc::new(client))
        },
        checks: Default::default(),
    }));
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let url = format!("http://{}", listener.local_addr().unwrap());
    let web = tokio::spawn(async move { axum::serve(listener, app).await.unwrap() });
    let http = reqwest::Client::new();
    let search = |params: &str| http.get(format!("{url}/api/search?q=凡人修仙传{params}"));
    let first: Value = search("").send().await.unwrap().json().await.unwrap();
    let mut initial_calls = std::mem::take(&mut *calls.lock().unwrap());
    initial_calls.sort();
    assert_eq!(initial_calls, ["anime/", "show/"]);
    assert_eq!(first["next"], json!({"show":42,"anime":42}));
    assert_eq!(
        search("&channel=off&before=42")
            .send()
            .await
            .unwrap()
            .status(),
        422
    );
    let next: Value = search("&channel=show&before=42")
        .send()
        .await
        .unwrap()
        .json()
        .await
        .unwrap();
    assert_eq!(
        next["resources"][0]["share_url"],
        "https://pan.quark.cn/s/show40"
    );
    assert_eq!(*calls.lock().unwrap(), ["show/42"]);
    calls.lock().unwrap().clear();
    let results: Value = http
        .get(format!("{url}/api/search?q=仙逆"))
        .send()
        .await
        .unwrap()
        .json()
        .await
        .unwrap();
    let items = results["resources"].as_array().unwrap();
    assert_eq!(items.len(), 2);
    assert_eq!(results["next"], json!({"show":13,"anime":11}));
    let title = items
        .iter()
        .find(|item| item["share_url"] == "https://pan.quark.cn/s/show13")
        .unwrap();
    assert_eq!(title["title"], "仙逆 4K 更新至172集");
    assert!(
        title["description"]
            .as_str()
            .unwrap()
            .contains("仙逆 4K 更新至172集\n描述：国漫")
    );
    let older: Value = http
        .get(format!("{url}/api/search?q=仙逆&channel=anime&before=11"))
        .send()
        .await
        .unwrap()
        .json()
        .await
        .unwrap();
    assert_eq!(older["resources"][0]["title"], "仙逆 剧场版");
    calls.lock().unwrap().clear();
    let browse = |folder: &str, page: u32| {
        http.post(format!("{url}/api/files"))
            .json(&json!({"share_url":"https://pan.quark.cn/s/show42","folder":folder,"page":page}))
    };
    let expired = http
        .post(format!("{url}/api/files"))
        .json(&json!({
            "share_url":next["resources"][0]["share_url"],"folder":"0","page":1
        }))
        .send()
        .await
        .unwrap();
    assert_eq!(expired.status(), 502);
    assert!(expired.text().await.unwrap().contains("分享失效"));
    let root: Value = browse("0", 1).send().await.unwrap().json().await.unwrap();
    assert_eq!(*calls.lock().unwrap(), ["0/1"]);
    assert_eq!(root["files"][0]["dir"], true);
    let one: Value = browse("a", 1).send().await.unwrap().json().await.unwrap();
    assert_eq!(one["has_more"], true);
    assert_eq!(one["files"][0]["size"], 1234567890);
    assert!(!one.to_string().contains("private"));
    let two: Value = browse("a", 2).send().await.unwrap().json().await.unwrap();
    assert_eq!(two["has_more"], false);
    assert_eq!(*calls.lock().unwrap(), ["0/1", "a/1", "a/2"]);
    calls.lock().unwrap().clear();
    let transfer = |fid: &str| {
        http.post(format!("{url}/api/transfer")).json(&json!({
            "link":{"share_url":"https://pan.quark.cn/s/show42"},"directory":"/",
            "files":[{"fid":"51","folder":"a","page":2},{"fid":fid,"folder":"b","page":1}]
        }))
    };
    assert_eq!(transfer("missing").send().await.unwrap().status(), 422);
    assert_eq!(*calls.lock().unwrap(), ["a/2", "b/1"]);
    calls.lock().unwrap().clear();
    let result: Value = transfer("52").send().await.unwrap().json().await.unwrap();
    assert_eq!(result, json!({"saved":2,"total":2}));
    assert_eq!(
        *calls.lock().unwrap(),
        ["a/2", "b/1", r#"save ["key51","key52"]"#]
    );
    web.abort();
    upstream.abort();
}

#[tokio::test]
async fn subscription_directory_changes_are_atomic_and_independent_of_tracking() {
    use crate::{server, service};
    let remote = Router::new()
        .route(
            "/tv/1",
            get(|| async { Json(json!({"status":"Returning Series","seasons":[]})) }),
        )
        .route(
            "/tv/1/season/1",
            get(|| async {
                Json(json!({"episodes":[
                    {"episode_number":172,"air_date":"2020-01-01"},
                    {"episode_number":173,"air_date":"2020-01-02"}
                ]}))
            }),
        )
        .route(
            "/file/sort",
            get(|Query(q): Query<HashMap<String, String>>| async move {
                let files = match q["pdir_fid"].as_str() {
                    "0" => json!([
                        {"fid":"old","dir":true,"file_name":"原目录"},
                        {"fid":"new","dir":true,"file_name":"新目录"},
                        {"fid":"empty","dir":true,"file_name":"空目录"},
                        {"fid":"bad","dir":true,"file_name":"无关目录"}
                    ]),
                    "old" => json!([{"fid":"1","dir":false,"file_name":"仙逆.S01E173.mp4"}]),
                    "new" => json!([{"fid":"2","dir":false,"file_name":"仙逆.S01E172.mp4"}]),
                    "bad" => json!([{"fid":"3","dir":false,"file_name":"说明.txt"}]),
                    "empty" => json!([]),
                    _ => unreachable!(),
                };
                Json(json!({"code":0,"data":{"list":files}}))
            }),
        );
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let host = format!("http://{}", listener.local_addr().unwrap());
    let fixture = tokio::spawn(async move { axum::serve(listener, remote).await.unwrap() });
    let dir = tempfile::tempdir().unwrap();
    let db = Arc::new(Store::open(dir.path().join("links.db")).unwrap());
    db.configure(&Settings {
        tmdb: host,
        cookie: "fixture=1".into(),
        telegram: false,
        ..Default::default()
    })
    .unwrap();
    let app = Arc::new(service::Application {
        repo: db.clone(),
        connect: local_clients,
        checks: Default::default(),
    });
    let sub: Subscription = serde_json::from_value(json!({
        "tmdb_id":1,"title":"仙逆","season":1,"keyword":"仙逆","start":1,"enabled":true,"directory":"/原目录/",
        "window":{"days":[7],"start":"18:00","end":"20:00","interval_minutes":5}
    }))
    .unwrap();
    let id = db.save(None, &sub).unwrap();
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let api = format!("http://{}/api", listener.local_addr().unwrap());
    let router = server::router(app.clone());
    let endpoint = tokio::spawn(async move { axum::serve(listener, router).await.unwrap() });
    let client = reqwest::Client::new();
    let url = format!("{api}/subscriptions/{id}");
    let directory = format!("{url}/directory");
    let status =
        |request: reqwest::RequestBuilder| async move { request.send().await.unwrap().status() };
    let bind = |path: &str| status(client.put(&directory).json(&json!({"path":path})));
    let entry = || serde_json::to_value(db.list().unwrap().pop().unwrap()).unwrap();
    app.run(Some(id), false).await.unwrap();
    assert_eq!(
        entry()["progress"]["files"]["173"]["name"],
        "仙逆.S01E173.mp4"
    );
    assert_eq!(bind("新目录").await, 422);
    assert_eq!(bind("/新目录/").await, 204);
    let current = entry();
    assert_eq!(current["directory"], "/新目录/");
    assert_eq!(current["enabled"], true);
    assert!(current["last"].is_null());
    assert_eq!(current["progress"]["missing"], json!([173]));
    assert!(current["progress"]["files"]["173"].is_null());
    assert_eq!(
        current["progress"]["files"]["172"]["name"],
        "仙逆.S01E172.mp4"
    );
    assert_eq!(bind("/无关目录/").await, 422);
    assert_eq!(bind("/不存在/").await, 502);
    assert_eq!(entry(), current);
    assert_eq!(status(client.delete(&directory)).await, 204);
    let mut unlinked = entry();
    assert!(
        unlinked["directory"].is_null()
            && unlinked["progress"].is_null()
            && unlinked["last"].is_null()
    );
    assert_eq!(unlinked["enabled"], false);
    assert_eq!(unlinked["window"], current["window"]);
    assert!(app.run(None, true).await.unwrap().is_empty());
    assert_eq!(
        status(client.post(format!("{api}/check?id={id}"))).await,
        422
    );
    assert_eq!(status(client.post(format!("{url}/refresh"))).await, 422);
    assert_eq!(
        status(client.post(format!("{api}/preview/live")).json(&unlinked)).await,
        422
    );
    unlinked["keyword"] = json!("仙逆 动漫");
    assert_eq!(status(client.put(&url).json(&unlinked)).await, 200);
    unlinked["enabled"] = json!(true);
    assert_eq!(status(client.put(&url).json(&unlinked)).await, 422);
    assert_eq!(bind("/空目录/").await, 204);
    assert_eq!(entry()["progress"]["missing"], json!([173]));
    assert_eq!(entry()["enabled"], false);
    assert_eq!(entry()["keyword"], "仙逆 动漫");
    assert_eq!(db.history(Some(id)).unwrap().len(), 1);
    endpoint.abort();
    fixture.abort();
}

#[tokio::test]
async fn nas_storage_is_private_and_rejects_unsafe_targets() {
    let dir = tempfile::tempdir().unwrap();
    let db = Arc::new(Store::open(dir.path().join("nas.db")).unwrap());
    let app = Arc::new(crate::service::Application {
        repo: db.clone(),
        connect: local_clients,
        checks: Default::default(),
    });
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let api = format!("http://{}/api/nas/storages", listener.local_addr().unwrap());
    let web = tokio::spawn(async move {
        axum::serve(listener, crate::server::router(app))
            .await
            .unwrap()
    });
    let client = reqwest::Client::new();
    let mut storage = json!({"name":"家庭","kind":1,"address":"https://nas.example/dav","username":"test","password":"fixture-secret","directory":"/剧集/"});
    let save = |s: &Value| client.post(&api).json(s).send();
    let result = save(&storage).await.unwrap();
    assert_eq!(result.status(), 200);
    let id = result.json::<i64>().await.unwrap();
    let list = client
        .get(&api)
        .send()
        .await
        .unwrap()
        .json::<Value>()
        .await
        .unwrap();
    assert_eq!(list[0]["id"], id);
    assert!(!list.to_string().contains("fixture-secret"));
    storage["id"] = json!(id);
    storage["password"] = json!("");
    storage["name"] = json!("家庭 NAS");
    assert_eq!(save(&storage).await.unwrap().status(), 200);
    storage["address"] = json!("https://other.example/");
    assert_eq!(save(&storage).await.unwrap().status(), 422);
    storage["address"] = json!("https://nas.example/dav");
    storage["directory"] = json!("/../outside");
    assert_eq!(save(&storage).await.unwrap().status(), 422);
    storage["kind"] = json!(2);
    storage["directory"] = json!("/");
    storage["address"] = json!("smb://host");
    assert_eq!(save(&storage).await.unwrap().status(), 422);
    web.abort();
}

#[tokio::test]
async fn quark_original_download_refreshes_session() {
    use axum::http::{HeaderMap, StatusCode, header::SET_COOKIE};
    use axum::response::IntoResponse;
    use futures_util::TryStreamExt;
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let base = format!("http://{}", listener.local_addr().unwrap());
    let address = format!("{base}/video");
    let fixture = Router::new()
        .route(
            "/file/download",
            post(
                move |headers: HeaderMap,
                      Query(q): Query<HashMap<String, String>>,
                      Json(body): Json<Value>| async move {
                    if !headers["user-agent"]
                        .to_str()
                        .unwrap()
                        .contains("quark-cloud-drive/2.5.20")
                        || headers.contains_key("origin")
                        || q.len() != 2
                    {
                        return (StatusCode::BAD_REQUEST, Json(json!({"code":23018})))
                            .into_response();
                    }
                    assert_eq!(q["fr"], "pc");
                    assert_eq!(q["pr"], "ucpro");
                    assert_eq!(headers["referer"], "https://pan.quark.cn");
                    assert_eq!(headers["accept"], "application/json, text/plain, */*");
                    assert_eq!(body, json!({"fids":["owned"]}));
                    let cookie = headers["cookie"].to_str().unwrap();
                    let data = Json(json!({"code":0,"data":[{"download_url":address}]}));
                    if cookie == "account=1; __puus=new==" {
                        return data.into_response();
                    }
                    assert!(matches!(cookie, "account=1; __puus=old" | "account=1"));
                    (
                        [
                            (SET_COOKIE, "other=ignored"),
                            (SET_COOKIE, "__puus=new==; Path=/; HttpOnly"),
                        ],
                        data,
                    )
                        .into_response()
                },
            ),
        )
        .route(
            "/video",
            get(|headers: HeaderMap| async move {
                assert!(
                    headers["user-agent"]
                        .to_str()
                        .unwrap()
                        .contains("quark-cloud-drive/2.5.20")
                );
                assert_eq!(headers["referer"], "https://pan.quark.cn");
                assert_eq!(headers["cookie"], "account=1; __puus=new==");
                assert!(!headers.contains_key("range"));
                "video"
            }),
        );
    let web = tokio::spawn(async move { axum::serve(listener, fixture).await.unwrap() });
    let dir = tempfile::tempdir().unwrap();
    let db = Store::open(dir.path().join("download.db")).unwrap();
    let mut settings = Settings {
        tmdb: base,
        cookie: "account=1; __puus=old".into(),
        ..Default::default()
    };
    db.configure(&settings).unwrap();
    for _ in 0..2 {
        let mut client = Clients::new(db.settings().unwrap()).unwrap();
        assert_eq!(
            client.quark_download_url,
            "https://drive.quark.cn/1/clouddrive/file/download"
        );
        client.quark_url = format!("{}/metadata", settings.tmdb);
        client.quark_download_url = format!("{}/file/download", settings.tmdb);
        let mut file = client.download("owned", None, &db).await.unwrap();
        assert_eq!(file.stream.try_next().await.unwrap().unwrap(), "video");
        assert_eq!(db.settings().unwrap().cookie, "account=1; __puus=new==");
    }
    settings.cookie = "account=1".into();
    let stale = local_clients(settings.clone()).unwrap();
    settings.cookie = "account=2".into();
    db.configure(&settings).unwrap();
    assert_eq!(
        stale
            .download("owned", None, &db)
            .await
            .unwrap()
            .stream
            .try_next()
            .await
            .unwrap()
            .unwrap(),
        "video"
    );
    assert_eq!(db.settings().unwrap().cookie, "account=2");
    web.abort();
}

const RANGE_PART: usize = 8 * 1024 * 1024;
const RANGE_TOTAL: usize = RANGE_PART + 3;

async fn ranged_video(
    axum::extract::Path(mode): axum::extract::Path<String>,
    headers: axum::http::HeaderMap,
) -> axum::response::Response {
    use axum::{http::StatusCode, response::IntoResponse};
    let range = headers.get("range").and_then(|h| h.to_str().ok());
    let (header, bytes) = match range {
        Some("bytes=0-8388607") if mode == "full" => return vec![7u8; RANGE_TOTAL].into_response(),
        Some("bytes=0-8388607") => (
            format!("bytes 0-8388607/{RANGE_TOTAL}"),
            vec![1u8; RANGE_PART],
        ),
        Some("bytes=8388608-8388610") => {
            let header = match mode.as_str() {
                "wrong" => format!("bytes 0-2/{RANGE_TOTAL}"),
                "changed" => format!("bytes 8388608-8388610/{}", RANGE_TOTAL + 1),
                "ignored" => return vec![2u8; 3].into_response(),
                _ => format!("bytes 8388608-8388610/{RANGE_TOTAL}"),
            };
            (header, vec![2u8; if mode == "short" { 2 } else { 3 }])
        }
        _ => return StatusCode::RANGE_NOT_SATISFIABLE.into_response(),
    };
    (
        StatusCode::PARTIAL_CONTENT,
        [("content-range", header)],
        bytes,
    )
        .into_response()
}

#[tokio::test]
async fn quark_download_checks_each_bounded_range() {
    use futures_util::TryStreamExt;
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let base = format!("http://{}", listener.local_addr().unwrap());
    let address = format!("{base}/video");
    let app = Router::new()
        .route(
            "/file/download",
            post(move |Json(data): Json<Value>| async move {
                let url = format!("{}/{}", address, data["fids"][0].as_str().unwrap());
                Json(json!({"code":0,"data":[{"download_url":url,"size":RANGE_TOTAL}]}))
            }),
        )
        .route("/video/{mode}", get(ranged_video));
    let server = tokio::spawn(async move { axum::serve(listener, app).await.unwrap() });
    let dir = tempfile::tempdir().unwrap();
    let db = Store::open(dir.path().join("ranges.db")).unwrap();
    let client = local_clients(Settings {
        tmdb: base,
        cookie: "fixture=1".into(),
        ..Default::default()
    })
    .unwrap();
    for mode in ["ok", "full", "wrong", "changed", "ignored", "short"] {
        let source = client.download(mode, None, &db).await.unwrap();
        let mut bytes = vec![];
        let result = source
            .stream
            .try_for_each(|chunk| {
                bytes.extend_from_slice(&chunk);
                std::future::ready(Ok(()))
            })
            .await;
        match mode {
            "ok" => {
                result.unwrap();
                assert_eq!(bytes.len(), RANGE_TOTAL);
                assert!(bytes[..RANGE_PART].iter().all(|v| *v == 1));
                assert_eq!(&bytes[RANGE_PART..], &[2, 2, 2]);
            }
            "full" => {
                result.unwrap();
                assert_eq!(bytes.len(), RANGE_TOTAL);
                assert!(bytes.iter().all(|v| *v == 7));
            }
            _ => {
                assert!(result.is_err(), "{mode} must fail");
                assert_eq!(bytes.len(), RANGE_PART);
            }
        }
    }
    server.abort();
}

// Use disposable shares only. Each run creates a new test video on each share.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
#[ignore = "requires PANFLIX_TEST_WEBDAV and PANFLIX_TEST_SMB disposable shares"]
async fn nas_downloads_to_webdav_and_smb() {
    use crate::service;
    use std::time::Duration;
    let webdav = std::env::var("PANFLIX_TEST_WEBDAV").unwrap();
    let smb = std::env::var("PANFLIX_TEST_SMB").unwrap();
    let episode = chrono::Utc::now().timestamp() as u32;
    let name = format!("示例 #&.S01E{episode}.mp4");
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let host = format!("http://{}", listener.local_addr().unwrap());
    let file_url = format!("{host}/video/ok");
    use std::sync::atomic::{AtomicU64, Ordering};
    let length = Arc::new(AtomicU64::new(RANGE_TOTAL as u64));
    let size = length.clone();
    let fixture=Router::new()
        .route("/tv/1", get(|| async {Json(json!({"status":"Returning Series","seasons":[]}))}))
        .route("/tv/1/season/1", get(move ||async move {Json(json!({"episodes":[{"episode_number":episode,"air_date":"2020-01-01","name":"示例分集"}]}))}))
        .route("/file/sort",get(move || async move {
            Json(json!({"code":0,"data":{"list":[{"fid":"owned","dir":false,"file_name":name,"size":size.load(Ordering::Relaxed)}]}}))
        }))
        .route("/file/download",post(move |Json(data):Json<Value>|async move {
            assert_eq!(data["fids"],json!(["owned"]));
            Json(json!({"code":0,"data":[{"download_url":file_url}]}))
        }))
        .route("/video/{mode}",get(ranged_video));
    let upstream = tokio::spawn(async move { axum::serve(listener, fixture).await.unwrap() });
    let dir = tempfile::tempdir().unwrap();
    let db = Arc::new(Store::open(dir.path().join("nas.db")).unwrap());
    db.configure(&Settings {
        tmdb: host,
        cookie: "fixture=1".into(),
        ..Default::default()
    })
    .unwrap();
    let app = Arc::new(service::Application {
        repo: db.clone(),
        connect: local_clients,
        checks: Default::default(),
    });
    let sub:Subscription=serde_json::from_value(json!({"tmdb_id":1,"title":"示例","season":1,"keyword":"示例","directory":"/","enabled":false,"start":1})).unwrap();
    let id = db.save(None, &sub).unwrap();
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let api = format!("http://{}/api", listener.local_addr().unwrap());
    let worker = tokio::spawn(service::nas::worker(app.clone()));
    let web = tokio::spawn(async move {
        axum::serve(listener, crate::server::router(app))
            .await
            .unwrap()
    });
    let http = reqwest::Client::new();
    let post = |path: &str| http.post(format!("{api}/{path}"));
    let link = format!("{api}/subscriptions/{id}/nas");
    for (kind, address) in [(1, webdav), (2, smb)] {
        let storage = json!({"kind":kind,"name":"临时","address":address,"username":std::env::var("PANFLIX_TEST_USER").unwrap_or_default(),"password":std::env::var("PANFLIX_TEST_PASSWORD").unwrap_or_default(),"directory":"/"});
        let store = post("nas/storages")
            .json(&storage)
            .send()
            .await
            .unwrap()
            .json::<i64>()
            .await
            .unwrap();
        let listing = post("nas/browse")
            .json(&json!({"storage":storage,"path":"/"}))
            .send()
            .await
            .unwrap();
        assert!(
            listing.status().is_success(),
            "browse {kind}: {}",
            listing.text().await.unwrap()
        );
        let response = http
            .put(&link)
            .json(&json!({"storage_id":store,"directory":"/","enabled":true,"mode":"new"}))
            .send()
            .await
            .unwrap();
        assert_eq!(response.text().await.unwrap(), "0");
        let sync = || {
            http.post(format!("{link}/sync"))
                .json(&json!({"mode":"missing"}))
                .send()
        };
        assert_eq!(sync().await.unwrap().text().await.unwrap(), "1");
        let jobs = format!("{api}/nas/downloads?id={id}");
        let latest = || http.get(&jobs).send();
        let mut completed = false;
        for _ in 0..80 {
            let task = latest().await.unwrap().json::<Value>().await.unwrap()[0].clone();
            assert_eq!(task["message"], "", "kind {kind} {task}");
            if task["state"] == 2 {
                assert_eq!(task["transferred"], RANGE_TOTAL as u64);
                completed = true;
                break;
            }
            tokio::time::sleep(Duration::from_millis(100)).await;
        }
        assert!(completed, "kind {kind}");
        assert_eq!(sync().await.unwrap().text().await.unwrap(), "0");
        assert_eq!(
            http.get(&link)
                .send()
                .await
                .unwrap()
                .json::<Value>()
                .await
                .unwrap()["latest"],
            episode
        );
        length.store(RANGE_TOTAL as u64 + 1, Ordering::Relaxed);
        assert_eq!(sync().await.unwrap().text().await.unwrap(), "1");
        for _ in 0..80 {
            let task = latest().await.unwrap().json::<Value>().await.unwrap()[0].clone();
            if task["state"] == 3 {
                assert!(task["message"].as_str().unwrap().contains("同名"));
                break;
            }
            tokio::time::sleep(Duration::from_millis(100)).await;
        }
        let status = http
            .get(&link)
            .send()
            .await
            .unwrap()
            .json::<Value>()
            .await
            .unwrap();
        assert_eq!(status["failed"], 1);
        assert_ne!(
            status["latest"], episode,
            "a size conflict must not count as synchronized"
        );
        length.store(RANGE_TOTAL as u64, Ordering::Relaxed);
    }
    worker.abort();
    web.abort();
    upstream.abort();
}
