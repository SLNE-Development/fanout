use std::net::SocketAddr;
use std::time::Duration;

use fanout_hub::config::Config;
use fanout_hub::state::AppState;
use fanout_hub::{auth, router, scheduler, storage};
use sqlx::postgres::PgPoolOptions;
use tracing_subscriber::EnvFilter;

#[tokio::main]
async fn main() {
    let filter = EnvFilter::try_from_default_env().unwrap_or_else(|_| EnvFilter::new("info,sqlx=warn,tower_http=info"));
    if std::env::var("LOG_FORMAT").is_ok_and(|f| f == "json") {
        tracing_subscriber::fmt().with_env_filter(filter).json().init();
    } else {
        tracing_subscriber::fmt().with_env_filter(filter).init();
    }

    if let Err(e) = run().await {
        tracing::error!("{e}");
        std::process::exit(1);
    }
}

async fn run() -> Result<(), String> {
    let cfg = Config::from_env()?;
    let db = PgPoolOptions::new()
        .max_connections(10)
        .acquire_timeout(Duration::from_secs(10))
        .connect(&cfg.database_url)
        .await
        .map_err(|e| format!("database: {e}"))?;
    sqlx::migrate!("./migrations").run(&db).await.map_err(|e| format!("migrations: {e}"))?;

    let store = storage::s3(&cfg.s3)?;
    let bind = cfg.bind_addr;
    let state = AppState::new(db, cfg, store);
    auth::bootstrap_admin(&state).await.map_err(|e| format!("bootstrap admin: {e}"))?;
    for (name, configured) in [
        ("YouTube", state.cfg.youtube.is_some()),
        ("TikTok", state.cfg.tiktok.is_some()),
        ("Instagram", state.cfg.instagram.is_some()),
    ] {
        if !configured {
            tracing::warn!("{name}: no credentials in ENV – connecting this platform is disabled");
        }
    }

    let worker = scheduler::spawn(state.clone());
    let listener = tokio::net::TcpListener::bind(bind).await.map_err(|e| format!("bind {bind}: {e}"))?;
    tracing::info!(%bind, "Fanout Hub listening");
    axum::serve(listener, router(state).into_make_service_with_connect_info::<SocketAddr>())
        .with_graceful_shutdown(async {
            let _ = tokio::signal::ctrl_c().await;
        })
        .await
        .map_err(|e| e.to_string())?;
    worker.abort();
    Ok(())
}
