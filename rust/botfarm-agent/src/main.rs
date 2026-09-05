use anyhow::Context;
use botfarm_agent::{AgentConfig, AppState, app};
use tracing::info;

#[tokio::main]
async fn main() -> anyhow::Result<()> {
    tracing_subscriber::fmt()
        .with_env_filter(
            tracing_subscriber::EnvFilter::try_from_default_env()
                .unwrap_or_else(|_| "botfarm_agent=info,tower_http=info".into()),
        )
        .init();

    let config = AgentConfig::from_env()?;
    let address = config.bind;
    let model = config.model.clone();
    let listener = tokio::net::TcpListener::bind(address)
        .await
        .context("failed to bind Rust agent server")?;

    info!(%address, %model, "Botfarm Axum agent server listening");
    axum::serve(listener, app(AppState::new(config)?))
        .with_graceful_shutdown(shutdown_signal())
        .await?;
    Ok(())
}

async fn shutdown_signal() {
    let _ = tokio::signal::ctrl_c().await;
}
