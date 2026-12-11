use std::error::Error;
use std::process::ExitCode;
use std::sync::Arc;

use clap::{Parser, Subcommand};
use nids_backend::config::Config;
use nids_backend::enrichment::Enrichment;
use nids_backend::events::AlertEvents;
use nids_backend::{api, auth, db, ingest, retention};
use sqlx::PgPool;
use tokio::net::TcpListener;

/// Backend del panel NIDS. Sin subcomando, arranca la ingesta y la API.
#[derive(Parser)]
struct Cli {
    #[command(subcommand)]
    command: Option<Command>,
}

#[derive(Subcommand)]
enum Command {
    /// Crea la cuenta del panel. La contraseña se pide por teclado.
    CreateUser {
        #[arg(long)]
        username: String,
        /// Cambia la contraseña de la cuenta que ya existe y cierra sus sesiones.
        #[arg(long)]
        reset: bool,
    },
}

#[tokio::main]
async fn main() -> ExitCode {
    let cli = Cli::parse();
    tracing_subscriber::fmt::init();
    match run(cli).await {
        Ok(()) => ExitCode::SUCCESS,
        Err(error) => {
            tracing::error!("{error}");
            ExitCode::FAILURE
        }
    }
}

async fn run(cli: Cli) -> Result<(), Box<dyn Error>> {
    // Sin `.env` se usan las variables del entorno.
    dotenvy::dotenv().ok();
    let config = Config::from_env()?;
    let pool = db::connect(&config.database_url).await.map_err(|error| {
        format!(
            "no se pudo preparar PostgreSQL (¿está en marcha? ¿es correcta DATABASE_URL?): {error}"
        )
    })?;
    match cli.command {
        None => serve(config, pool).await,
        Some(Command::CreateUser { username, reset }) => create_user(&pool, &username, reset).await,
    }
}

async fn create_user(pool: &PgPool, username: &str, reset: bool) -> Result<(), Box<dyn Error>> {
    let minimum = auth::MIN_PASSWORD_CHARS;
    let password =
        rpassword::prompt_password(format!("Contraseña (mínimo {minimum} caracteres): "))?;
    if password != rpassword::prompt_password("Repítela: ")? {
        return Err("las contraseñas no coinciden".into());
    }
    auth::create_user(pool, username, &password, reset).await?;
    println!("Cuenta \"{}\" lista.", username.trim());
    Ok(())
}

async fn serve(config: Config, pool: PgPool) -> Result<(), Box<dyn Error>> {
    if !config.data_dir.is_dir() {
        // Si la ruta está mal, el panel quedaría vacío sin ningún error.
        tracing::warn!(dir = %config.data_dir.display(), "NIDS_DATA_DIR no existe todavía");
    }
    if !config.bind.ip().is_loopback() {
        tracing::warn!(bind = %config.bind, "la API queda accesible desde fuera de este equipo");
    }

    let listener = TcpListener::bind(config.bind)
        .await
        .map_err(|error| format!("no se pudo escuchar en {}: {error}", config.bind))?;
    tracing::info!("API en http://{}/api/v1", listener.local_addr()?);
    let enrichment = Arc::new(Enrichment::load(
        config.geoip_country.as_deref(),
        config.geoip_asn.as_deref(),
        config.oui_file.as_deref(),
    ));
    let events = AlertEvents::default();
    ingest::spawn_all(&pool, &config.data_dir, config.lan, &events);
    retention::spawn(pool.clone());
    // Al parar no se espera a que acaben las conexiones: los canales de avisos no
    // terminan nunca. Cortar es seguro, porque todo se guarda en transacciones.
    tokio::select! {
        result = axum::serve(listener, api::router(pool, events, config.lan, enrichment)) => Ok(result?),
        _ = tokio::signal::ctrl_c() => Ok(()),
    }
}
