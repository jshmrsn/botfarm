use anyhow::Context;
use botfarm_server::{AppState, app};
use std::{net::SocketAddr, path::PathBuf};
use tracing::info;

#[tokio::main]
async fn main() -> anyhow::Result<()> {
    tracing_subscriber::fmt()
        .with_env_filter(
            tracing_subscriber::EnvFilter::try_from_default_env()
                .unwrap_or_else(|_| "botfarm_server=info,tower_http=info".into()),
        )
        .init();
    let address: SocketAddr = std::env::var("BOTFARM_BIND")
        .unwrap_or_else(|_| "127.0.0.1:5001".into())
        .parse()
        .context("invalid BOTFARM_BIND")?;
    let public_dir = std::env::var_os("BOTFARM_PUBLIC_DIR")
        .map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from("client/public"));
    let listener = tokio::net::TcpListener::bind(address)
        .await
        .context("failed to bind server")?;
    info!(%address, assets = %public_dir.display(), "Botfarm Axum server listening");
    axum::serve(listener, app(AppState::from_env(), public_dir))
        .with_graceful_shutdown(shutdown_signal())
        .await?;
    Ok(())
}

async fn shutdown_signal() {
    let _ = tokio::signal::ctrl_c().await;
}
