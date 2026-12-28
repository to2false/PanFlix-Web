use crate::{
    conf::Config,
    data::{Clients, Store},
    service,
};
use axum::{
    Router,
    http::header,
    response::Html,
    routing::{get, post, put},
};
use std::sync::Arc;

pub fn router(app: service::App) -> Router {
    Router::new()
        .merge(service::nas::routes())
        .route("/api/library", get(service::library))
        .route("/api/subscriptions", get(service::list).post(service::save))
        .route(
            "/api/subscriptions/{id}/progress",
            get(service::episode_progress),
        )
        .route(
            "/api/subscriptions/{id}",
            put(service::save).delete(service::delete),
        )
        .route("/api/subscriptions/{id}/refresh", post(service::refresh))
        .route(
            "/api/subscriptions/{id}/directory",
            put(service::link_directory).delete(service::unlink_directory),
        )
        .route("/api/preview", post(service::preview))
        .route(
            "/",
            get(|| async { Html(include_str!("../../../frontend/dist/index.html")) }),
        )
        .route(
            "/app.js",
            get(|| async {
                (
                    [(header::CONTENT_TYPE, "text/javascript; charset=utf-8")],
                    include_str!("../../../frontend/dist/app.js"),
                )
            }),
        )
        .route(
            "/style.css",
            get(|| async {
                (
                    [(header::CONTENT_TYPE, "text/css; charset=utf-8")],
                    include_str!("../../../frontend/dist/style.css"),
                )
            }),
        )
        .route("/api/preview/live", post(service::live))
        .route("/api/check", post(service::check))
        .route("/api/tasks", get(service::history))
        .route(
            "/api/settings",
            get(service::settings).put(service::configure),
        )
        .route("/api/settings/test/{kind}", post(service::test))
        .route(
            "/api/settings/test/telegram/{id}",
            post(service::test_channel),
        )
        .route("/api/shows", get(service::shows))
        .route("/api/shows/{id}", get(service::series))
        .route("/api/shows/{id}/{season}", get(service::season))
        .route("/api/search", get(service::search))
        .route("/api/directory", get(service::directory))
        .route("/api/files", post(service::files))
        .route("/api/transfer", post(service::transfer))
        .with_state(app)
}

pub async fn run() -> Result<(), Box<dyn std::error::Error>> {
    let config = Config::load()?;
    std::fs::create_dir_all(&config.data)?;
    let repo = Store::open(config.data.join("panflix.db"))?;
    let listener = tokio::net::TcpListener::bind(config.bind).await?;
    println!("PanFlix http://{}", listener.local_addr()?);
    let app = Arc::new(service::Application {
        repo: Arc::new(repo),
        connect: Clients::connect,
        checks: tokio::sync::Mutex::new(()),
    });
    tokio::spawn(service::nas::worker(app.clone()));
    let worker = app.clone();
    tokio::spawn(async move {
        loop {
            if let Err(err) = worker.run(None, true).await {
                eprintln!("定时检查失败 · {err}");
            }
            tokio::time::sleep(std::time::Duration::from_secs(30)).await;
        }
    });
    axum::serve(listener, router(app)).await?;
    Ok(())
}
