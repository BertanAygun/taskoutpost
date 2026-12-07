use std::path::PathBuf;

use anyhow::{Context, bail};
use taskoutpost::config::Config;
use tracing_subscriber::EnvFilter;

#[tokio::main]
async fn main() -> anyhow::Result<()> {
    tracing_subscriber::fmt()
        .with_env_filter(EnvFilter::try_from_default_env().unwrap_or_else(|_| "info".into()))
        .init();
    let mut args = std::env::args().skip(1);
    let (path, required) = match args.next().as_deref() {
        Some("--config") => (
            PathBuf::from(args.next().context("--config requires a file path")?),
            true,
        ),
        Some("--version") => {
            // Packaging requires the exact version string, so test builds cannot ship.
            let suffix = if cfg!(feature = "test-clock") {
                " (test-clock)"
            } else {
                ""
            };
            println!("taskoutpost {}{suffix}", env!("CARGO_PKG_VERSION"));
            return Ok(());
        }
        Some("--help") => {
            println!(
                "taskoutpost [--config FILE]\nConfig defaults to TASKOUTPOST_CONFIG or /config/config.json.\nTASKOUTPOST_* variables override file settings; see docs/deployment.md."
            );
            return Ok(());
        }
        Some(_) => bail!("Unknown argument; use --help"),
        None => match std::env::var_os("TASKOUTPOST_CONFIG") {
            Some(path) => (PathBuf::from(path), true),
            None => (PathBuf::from("/config/config.json"), false),
        },
    };
    if args.next().is_some() {
        bail!("Unexpected additional arguments");
    }
    if !required && !path.exists() {
        tracing::info!("No configuration file at the default path; using environment variables");
    }
    let config = Config::load(&path, required)?;
    let overrides = taskoutpost::config::environment_overrides(|name| std::env::var_os(name));
    if !overrides.is_empty() {
        tracing::info!(variables = ?overrides, "Configuration overridden by environment");
    }
    let bind = config.bind;
    let app = taskoutpost::application(config).await?;
    let listener = tokio::net::TcpListener::bind(bind).await?;
    tracing::info!(address = %listener.local_addr()?, "Task Outpost ready");
    axum::serve(listener, app)
        .with_graceful_shutdown(shutdown())
        .await?;
    Ok(())
}

async fn shutdown() {
    #[cfg(unix)]
    {
        use tokio::signal::unix::{SignalKind, signal};
        if let Ok(mut terminate) = signal(SignalKind::terminate()) {
            tokio::select! {
                _ = tokio::signal::ctrl_c() => {},
                _ = terminate.recv() => {},
            }
            return;
        }
    }
    let _ = tokio::signal::ctrl_c().await;
}
