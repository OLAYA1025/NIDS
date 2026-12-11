//! Binario del backend.
//!
//! Uso, desde la raíz del repositorio (donde está `.env`):
//!
//!     cargo run --manifest-path backend/Cargo.toml -p nids-backend
//!         Arranca la API y la ingesta.
//!
//!     cargo run --manifest-path backend/Cargo.toml -p nids-backend -- create-user admin
//!         Crea la cuenta del panel (o cambia su contraseña). Pide la
//!         contraseña sin mostrarla; con `--password-stdin` la lee de la
//!         entrada estándar (para scripts).

use std::io::{BufRead, IsTerminal};
use std::sync::Arc;

use anyhow::{Context, bail};
use nids_adapter_enrich::{GeoIp, OuiTable};
use nids_adapter_postgres::{MIGRATOR, connect};
use nids_application::auth::CreateUser;
use nids_application::network::{IpInfoSource, VendorSource};
use nids_backend::config::Config;
use nids_backend::{Components, data_source, workers};
use sqlx::PgPool;
use tracing_subscriber::EnvFilter;

const USAGE: &str = "uso:
  nids-backend                                 arranca la API y la ingesta
  nids-backend create-user <usuario>           crea la cuenta (pide la contraseña)
  nids-backend create-user <usuario> --password-stdin";

/// Lo que se pide por línea de órdenes.
enum Command {
    Serve,
    CreateUser {
        username: String,
        password_stdin: bool,
    },
}

fn parse_args(args: &[String]) -> anyhow::Result<Command> {
    match args {
        [] => Ok(Command::Serve),
        [cmd, rest @ ..] if cmd == "create-user" => match rest {
            [user] => Ok(Command::CreateUser {
                username: user.clone(),
                password_stdin: false,
            }),
            [user, flag] if flag == "--password-stdin" => Ok(Command::CreateUser {
                username: user.clone(),
                password_stdin: true,
            }),
            _ => bail!("{USAGE}"),
        },
        _ => bail!("{USAGE}"),
    }
}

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

    let args: Vec<String> = std::env::args().skip(1).collect();
    let command = parse_args(&args)?;
    let config = Config::from_env()?;
    let pool = open_database(&config).await?;

    match command {
        Command::Serve => serve(config, pool).await,
        Command::CreateUser {
            username,
            password_stdin,
        } => create_user(pool, &username, password_stdin).await,
    }
}

/// Conecta con PostgreSQL y aplica las migraciones pendientes.
async fn open_database(config: &Config) -> anyhow::Result<PgPool> {
    // `.context(...)` añade una explicación al error si algo falla.
    let pool = connect(&config.database_url)
        .await
        .context("no se pudo conectar a PostgreSQL; ¿está en marcha `docker compose up -d`?")?;
    MIGRATOR
        .run(&pool)
        .await
        .context("no se pudieron aplicar las migraciones")?;
    tracing::info!("base de datos lista y migraciones aplicadas");
    Ok(pool)
}

async fn serve(config: Config, pool: PgPool) -> anyhow::Result<()> {
    if !config.bind.ip().is_loopback() {
        tracing::warn!(bind = %config.bind, "NIDS_BIND no es local: la API queda accesible desde la red");
    }
    tracing::info!(lan = %config.lan, "subred del laboratorio");
    let components = Components::with_lan(pool, config.lan)
        .with_enrichment(open_geoip(&config), open_oui(&config));

    // Ingesta: una tarea por fichero del contrato.
    report_data_dir(&config.data_dir);
    let source = data_source(&config.data_dir).context("no se pudieron cargar los esquemas")?;
    for ingest in components.ingesters(source) {
        workers::spawn_ingest(ingest);
    }

    match components.enrichment() {
        Some(task) => {
            workers::spawn_enrichment(task);
        }
        None => tracing::info!(
            "sin bases de país y ASN (NIDS_GEOIP_COUNTRY, NIDS_GEOIP_ASN): se mostrará \"desconocido\""
        ),
    }
    workers::spawn_retention(components.retention());

    let app = components.router();
    let listener = tokio::net::TcpListener::bind(config.bind)
        .await
        .with_context(|| format!("no se pudo escuchar en {}", config.bind))?;
    tracing::info!(
        "API en http://{}/api/v1 (documentación en /api/docs)",
        config.bind
    );

    axum::serve(listener, app)
        .with_graceful_shutdown(shutdown_signal())
        .await
        .context("el servidor HTTP terminó con un error")?;
    tracing::info!("servidor parado");
    Ok(())
}

/// `create-user`: la contraseña nunca va en la línea de órdenes (quedaría en
/// el historial de la terminal) ni en ningún fichero del repositorio.
async fn create_user(pool: PgPool, username: &str, password_stdin: bool) -> anyhow::Result<()> {
    let password = if password_stdin || !std::io::stdin().is_terminal() {
        let mut line = String::new();
        std::io::stdin()
            .lock()
            .read_line(&mut line)
            .context("no se pudo leer la contraseña de la entrada estándar")?;
        line.trim_end_matches(['\r', '\n']).to_owned()
    } else {
        let first = rpassword::prompt_password("Contraseña (no se muestra): ")?;
        let second = rpassword::prompt_password("Repítela: ")?;
        if first != second {
            bail!("las contraseñas no coinciden");
        }
        first
    };

    let auth = Components::new(pool).auth();
    match auth.create_user(username, &password).await {
        Ok(CreateUser::Created(u)) => println!("Cuenta {:?} creada.", u.username),
        Ok(CreateUser::PasswordChanged(u)) => println!(
            "La cuenta {:?} ya existía: contraseña cambiada y sesiones cerradas.",
            u.username
        ),
        Err(e) => bail!("{e}"),
    }
    Ok(())
}

/// Abre las bases de país y ASN. Si una ruta está mal, se avisa y el backend
/// sigue sin ellas (el panel muestra "desconocido").
fn open_geoip(config: &Config) -> Option<Arc<dyn IpInfoSource>> {
    match GeoIp::open(config.geoip_country.as_deref(), config.geoip_asn.as_deref()) {
        Ok(Some(geo)) => {
            tracing::info!(?geo, "bases de país y ASN cargadas");
            Some(Arc::new(geo))
        }
        Ok(None) => None,
        Err(e) => {
            tracing::warn!("{e}; se sigue sin país ni ASN");
            None
        }
    }
}

/// Abre la lista de fabricantes, con la misma regla.
fn open_oui(config: &Config) -> Option<Arc<dyn VendorSource>> {
    let path = config.oui_file.as_deref()?;
    match OuiTable::open(path) {
        Ok(table) => {
            tracing::info!(fabricantes = table.len(), "lista de fabricantes cargada");
            Some(Arc::new(table))
        }
        Err(e) => {
            tracing::warn!("{e}; se sigue sin fabricantes");
            None
        }
    }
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
            "el directorio de datos no existe: arranca el backend desde la raíz \
             del repositorio o pon una ruta absoluta en NIDS_DATA_DIR"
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

#[cfg(test)]
mod tests {
    use super::*;

    fn args(list: &[&str]) -> Vec<String> {
        list.iter().map(|s| (*s).to_owned()).collect()
    }

    #[test]
    fn no_arguments_serves() {
        assert!(matches!(parse_args(&args(&[])), Ok(Command::Serve)));
    }

    #[test]
    fn create_user_takes_a_name_and_optional_flag() {
        assert!(matches!(
            parse_args(&args(&["create-user", "admin"])),
            Ok(Command::CreateUser {
                password_stdin: false,
                ..
            })
        ));
        assert!(matches!(
            parse_args(&args(&["create-user", "admin", "--password-stdin"])),
            Ok(Command::CreateUser {
                password_stdin: true,
                ..
            })
        ));
    }

    #[test]
    fn password_on_the_command_line_is_refused() {
        assert!(parse_args(&args(&["create-user", "admin", "secreto123456"])).is_err());
        assert!(parse_args(&args(&["otra-cosa"])).is_err());
    }
}
