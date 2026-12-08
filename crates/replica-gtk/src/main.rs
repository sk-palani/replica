mod application;
mod group_item;
mod paths;
mod preview;
mod session;
mod similar_scan;
mod thumbnails;
mod trash;
mod util;
mod window;

use anyhow::Result;
use application::ReplicaApplication;
use tracing_subscriber::EnvFilter;

fn main() -> Result<()> {
    tracing_subscriber::fmt()
        .with_env_filter(
            EnvFilter::try_from_default_env().unwrap_or_else(|_| EnvFilter::new("info")),
        )
        .init();

    let app = ReplicaApplication::new();
    app.run();
    Ok(())
}
