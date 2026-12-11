use std::error::Error;
use std::process::ExitCode;

use nids_backend::config::Config;
use nids_backend::{api, db, ingest};
use tokio::net::TcpListener;

#[tokio::main]
async fn main() -> ExitCode {
    tracing_subscriber::fmt::init();
    match run().await {
        Ok(()) => ExitCode::SUCCESS,
        Err(error) => {
            tracing::error!("{error}");
            ExitCode::FAILURE
        }
    }
}

async fn run() -> Result<(), Box<dyn Error>> {
    // Sin `.env` se usan las variables del entorno.
    dotenvy::dotenv().ok();
    let config = Config::from_env()?;

    if !config.data_dir.is_dir() {
        // Si la ruta está mal, el panel quedaría vacío sin ningún error.
        tracing::warn!(dir = %config.data_dir.display(), "NIDS_DATA_DIR no existe todavía");
    }
    if !config.bind.ip().is_loopback() {
        tracing::warn!(bind = %config.bind, "la API queda accesible desde fuera de este equipo");
    }

    let pool = db::connect(&config.database_url).await.map_err(|error| {
        format!(
            "no se pudo preparar PostgreSQL (¿está en marcha? ¿es correcta DATABASE_URL?): {error}"
        )
    })?;
    let listener = TcpListener::bind(config.bind)
        .await
        .map_err(|error| format!("no se pudo escuchar en {}: {error}", config.bind))?;
    tracing::info!("API en http://{}/api/v1", listener.local_addr()?);
    ingest::spawn_all(&pool, &config.data_dir);
    axum::serve(listener, api::router(pool))
        .with_graceful_shutdown(async {
            tokio::signal::ctrl_c().await.ok();
        })
        .await?;
    Ok(())
}
