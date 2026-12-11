//! Binario del backend: la "raíz de composición".
//!
//! Es el único sitio que conoce todas las piezas: lee la configuración, crea
//! los adaptadores concretos (PostgreSQL), los pasa a los casos de uso y
//! arranca el servidor HTTP. El resto del código solo conoce los puertos.
//!
//! Uso, desde la raíz del repositorio (donde está `.env`):
//!
//!     cargo run --manifest-path backend/Cargo.toml -p nids-backend

mod config;
mod workers;

use std::sync::Arc;

use anyhow::Context;
use nids_adapter_files::JsonlDirectory;
use nids_adapter_http::{AppState, router};
use nids_adapter_postgres::{MIGRATOR, PgStore, connect};
use nids_application::health::CheckHealth;
use nids_application::ingest::IngestFile;
use nids_application::ports::SystemClock;
use nids_domain::ingest::ContractFile;
use tracing_subscriber::EnvFilter;

use crate::config::Config;

// `#[tokio::main]` arranca el motor asíncrono de Tokio y ejecuta `main` dentro.
// `anyhow::Result` acepta cualquier error y lo muestra con su contexto.
#[tokio::main]
async fn main() -> anyhow::Result<()> {
    // Carga `.env` si existe (buscándolo hacia arriba desde la carpeta actual).
    // Si no existe no pasa nada: las variables pueden venir del entorno.
    let _ = dotenvy::dotenv();

    // Registro (log). Nivel por defecto `info`; se cambia con `RUST_LOG=debug`.
    tracing_subscriber::fmt()
        .with_env_filter(
            EnvFilter::try_from_default_env().unwrap_or_else(|_| EnvFilter::new("info")),
        )
        .init();

    let config = Config::from_env()?;
    if !config.bind.ip().is_loopback() {
        tracing::warn!(bind = %config.bind, "NIDS_BIND no es local: la API queda accesible desde la red");
    }

    // `.context(...)` añade una explicación al error si algo falla.
    let pool = connect(&config.database_url)
        .await
        .context("no se pudo conectar a PostgreSQL; ¿está en marcha `docker compose up -d`?")?;
    MIGRATOR
        .run(&pool)
        .await
        .context("no se pudieron aplicar las migraciones")?;
    tracing::info!("base de datos lista y migraciones aplicadas");

    // Adaptadores concretos -> casos de uso. `PgStore` implementa varios
    // puertos, así que el mismo valor (dentro de un `Arc`) se pasa a todos.
    let store = Arc::new(PgStore::new(pool));
    let clock = Arc::new(SystemClock);

    // Ingesta: una tarea por fichero del contrato.
    report_data_dir(&config.data_dir);
    let source = Arc::new(
        JsonlDirectory::new(&config.data_dir).context("no se pudieron cargar los esquemas")?,
    );
    for file in ContractFile::ALL {
        workers::spawn_ingest(IngestFile::new(
            *file,
            source.clone(),
            store.clone(),
            clock.clone(),
        ));
    }

    let health = CheckHealth::new(store.clone(), store, clock);
    let app = router(AppState {
        health: Arc::new(health),
    });

    let listener = tokio::net::TcpListener::bind(config.bind)
        .await
        .with_context(|| format!("no se pudo escuchar en {}", config.bind))?;
    tracing::info!("API en http://{}/api/v1/health", config.bind);

    axum::serve(listener, app)
        .with_graceful_shutdown(shutdown_signal())
        .await
        .context("el servidor HTTP terminó con un error")?;
    tracing::info!("servidor parado");
    Ok(())
}

/// Avisa si el directorio de datos no existe. La guía lo advierte: con una
/// ruta relativa y el backend arrancado desde otra carpeta, el panel quedaría
/// vacío sin dar ningún error.
fn report_data_dir(dir: &std::path::Path) {
    let shown = std::path::absolute(dir).unwrap_or_else(|_| dir.to_path_buf());
    if dir.is_dir() {
        tracing::info!(dir = %shown.display(), "directorio de datos");
    } else {
        tracing::warn!(
            dir = %shown.display(),
            "el directorio de datos no existe: arranca el backend desde la raíz del              repositorio o pon una ruta absoluta en NIDS_DATA_DIR"
        );
    }
}

/// Espera a Ctrl-C para parar el servidor de forma ordenada: deja terminar
/// las peticiones en curso antes de salir.
async fn shutdown_signal() {
    if let Err(e) = tokio::signal::ctrl_c().await {
        tracing::error!("no se pudo escuchar Ctrl-C: {e}");
    }
}
