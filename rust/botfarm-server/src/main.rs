use anyhow::Context;
use botfarm_server::{AppState, app, config::ServerConfig};
use std::net::SocketAddr;
use tracing::info;

#[tokio::main]
async fn main() -> anyhow::Result<()> {
    tracing_subscriber::fmt()
        .with_env_filter(
            tracing_subscriber::EnvFilter::try_from_default_env()
                .unwrap_or_else(|_| "botfarm_server=info,tower_http=info".into()),
        )
        .init();
    let config = ServerConfig::from_env()?;
    let address: SocketAddr = config.bind;
    let public_dir = config.public_dir.clone();
    let state = AppState::from_config(config).await?;
    let listener = tokio::net::TcpListener::bind(address)
        .await
        .context("failed to bind server")?;
    info!(%address, assets = %public_dir.display(), "Botfarm Axum server listening");
    axum::serve(
        listener,
        app(state, public_dir).into_make_service_with_connect_info::<SocketAddr>(),
    )
    .with_graceful_shutdown(shutdown_signal())
    .await?;
    Ok(())
}

async fn shutdown_signal() {
    let _ = tokio::signal::ctrl_c().await;
}
