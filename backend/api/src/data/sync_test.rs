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
        .route("/file/sort",get(move |Query(q):Query<HashMap<String,String>>| {
            let saved = directory.lock().unwrap().iter().any(|s|s=="partial");
            async move {
                let page=match q["_page"].as_str() {
                    "1"=>json!({"fid":"a","dir":false,"file_name":"说明.txt"}),
                    "2"=>json!({"fid":"b","dir":false,"file_name":"198.mp4"}),
                    _=>json!({"fid":"saved200","dir":false,"file_name":"剧.S01E200.mp4"}),
                };
                Json(json!({"code":0,"metadata":{"_total":if saved {3} else {2}},"data":{"list":[page]}}))
            }
        }))
        .route("/public",get(|Query(q):Query<HashMap<String,String>>|async move {
            assert_eq!(q["q"],"剧 & 年番");
            if q.contains_key("before"){
                assert_eq!(q["before"],"41");
                return r#"<div class="tgme_channel_history"></div>"#
            }
            r#"<div class="tgme_widget_message" data-post="public/42">
            <div class="tgme_widget_message_text">剧<br>提取码: AB12<a href="https://pan.quark.cn/s/test">链接</a></div>
            <time datetime="2025-01-02T12:00:00+00:00"></time></div>
            <div class="tgme_widget_message" data-post="public/41">
            <div class="tgme_widget_message_text">剧<br>提取码: AB12<a href="https://pan.quark.cn/s/backup">备用</a></div>
            <time datetime="2025-01-01T12:00:00+00:00"></time></div>"#
        }))
        .route("/share/sharepage/token",post(|Json(v):Json<Value>|async move{
            assert_eq!(v["passcode"],"AB12");
            Json(json!({"code":0,"data":{"stoken":"token"}}))
        }))
        .route("/share/sharepage/detail",get(||async{Json(json!({"code":0,"data":{"list":[
            {"fid":"2","file_name":"S01E199.mp4","dir":false,"share_fid_token":"key"},
            {"fid":"3","file_name":"剧.S01E200.mp4","dir":false,"share_fid_token":"key200"}
        ]}}))}))
        .route("/share/sharepage/save",post(move |Json(v):Json<Value>|async move{
            let mut log=writes.lock().unwrap();
            log.push(v["pwd_id"].as_str().unwrap().to_owned());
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
        channels: vec!["public".into()],
        ..Default::default()
    };
    let mut client = Clients::new(settings.clone()).unwrap();
    client.tmdb_url = base.clone();
    client.telegram_url = base.clone();
    client.quark_url = base.clone();
    let dir = tempfile::tempdir().unwrap();
    let db = Store::open(dir.path().join("history.db")).unwrap();
    let sub = || {
        serde_json::from_value(
            json!({"tmdb_id":1,"title":"剧","keyword":"剧 & 年番","directory":"/",
        "season":1,"start":198,"enabled":true}),
        )
        .unwrap()
    };
    let id = db.save(None, &sub()).unwrap();
    let preview = Task::check(&client, &settings, sub(), None, Trigger::Preview).await;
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
    db.record(id, &task).unwrap();
    let detail = db.episode_progress(id).unwrap();
    assert!(!detail.stale);
    assert_eq!(detail.matches.len(), task.matches.len());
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
