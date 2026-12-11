//! Ingesta: pasa a PostgreSQL las líneas nuevas de los ficheros del contrato.
//!
//! Cada fichero tiene su tarea. Las filas y la posición leída se guardan en la
//! misma transacción, así que un corte no deja datos a medias, y releer un
//! fichero no duplica nada porque cada línea tiene su identificador.

mod alerts;
mod reader;

use std::fmt;
use std::marker::PhantomData;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::Duration;

use chrono::{DateTime, Utc};
use jsonschema::Validator;
use serde::de::DeserializeOwned;
use serde_json::Value;
use sqlx::{PgConnection, PgPool};
use tokio::time::MissedTickBehavior;

pub use alerts::{Alerts, FlowAlerts};
use reader::{Batch, Cursor};

const POLL_INTERVAL: Duration = Duration::from_secs(1);

/// Un fichero del contrato: cómo se llama, qué trae cada línea y dónde se guarda.
pub trait ContractFile: Send + Sync + 'static {
    const NAME: &'static str;
    /// JSON Schema de una línea (`contract/v1/`).
    const SCHEMA: &'static str;
    type Line: DeserializeOwned + Send + Sync + 'static;

    /// La hora del dato.
    fn ts(line: &Self::Line) -> DateTime<Utc>;

    /// Guarda las líneas. Repetir una ya guardada no hace nada.
    fn insert(
        connection: &mut PgConnection,
        lines: &[Self::Line],
    ) -> impl Future<Output = sqlx::Result<()>> + Send;
}

/// Arranca una tarea por fichero. Duran lo que dure el programa.
pub fn spawn_all(pool: &PgPool, data_dir: &Path) {
    tokio::spawn(Ingestor::<Alerts>::new(pool.clone(), data_dir).run());
    tokio::spawn(Ingestor::<FlowAlerts>::new(pool.clone(), data_dir).run());
}

pub struct Ingestor<F> {
    pool: PgPool,
    path: PathBuf,
    validator: Arc<Validator>,
    file: PhantomData<F>,
}

impl<F: ContractFile> Ingestor<F> {
    pub fn new(pool: PgPool, data_dir: &Path) -> Self {
        let schema = serde_json::from_str(F::SCHEMA).expect("el esquema incrustado es JSON");
        let validator = jsonschema::draft202012::options()
            // Sin esto, `format` (uuid, ipv4, ipv6) no se comprobaría.
            .should_validate_formats(true)
            .build(&schema)
            .expect("el esquema incrustado es válido");
        Self {
            pool,
            path: data_dir.join(F::NAME),
            validator: Arc::new(validator),
            file: PhantomData,
        }
    }

    /// Lee lo nuevo cada segundo, sin terminar nunca: un fallo se reintenta.
    async fn run(self) {
        let mut ticks = tokio::time::interval(POLL_INTERVAL);
        ticks.set_missed_tick_behavior(MissedTickBehavior::Delay);
        let mut last_error = None;
        loop {
            ticks.tick().await;
            match self.ingest_new().await {
                Ok(0) => last_error = None,
                Ok(lines) => {
                    last_error = None;
                    tracing::info!(file = F::NAME, lines, "líneas leídas");
                }
                // El mismo fallo se repetiría cada segundo: se avisa una vez.
                Err(error) => {
                    let message = error.to_string();
                    if last_error.as_ref() != Some(&message) {
                        tracing::error!(file = F::NAME, "{message}; se reintentará");
                        last_error = Some(message);
                    }
                }
            }
        }
    }

    /// Guarda todas las líneas nuevas y devuelve cuántas eran válidas.
    pub async fn ingest_new(&self) -> Result<usize, IngestError> {
        let mut total = 0;
        while let Some(valid) = self.ingest_batch().await? {
            total += valid;
        }
        Ok(total)
    }

    /// `None` si no había nada nuevo.
    async fn ingest_batch(&self) -> Result<Option<usize>, IngestError> {
        let cursor = self.load_cursor().await?;
        let path = self.path.clone();
        let validator = self.validator.clone();
        // Leer del disco y validar bloquean: fuera de los hilos que atienden la API.
        let read = tokio::task::spawn_blocking(move || {
            let batch = reader::read_batch(&path, &cursor)?;
            Ok::<_, std::io::Error>(batch.map(|batch| {
                let lines = parse::<F>(&validator, &batch);
                (batch, lines)
            }))
        });
        let Some((batch, lines)) = read.await.expect("la lectura no entra en pánico")? else {
            return Ok(None);
        };
        if batch.restarted {
            tracing::info!(
                file = F::NAME,
                "fichero truncado o sustituido: se lee entero"
            );
        }

        let mut transaction = self.pool.begin().await?;
        if !lines.is_empty() {
            F::insert(&mut transaction, &lines).await?;
        }
        let newest = lines.iter().map(F::ts).max();
        save_cursor(&mut transaction, F::NAME, &batch, newest).await?;
        transaction.commit().await?;
        Ok(Some(lines.len()))
    }

    async fn load_cursor(&self) -> sqlx::Result<Cursor> {
        let row = sqlx::query!(
            "SELECT position, file_id, head FROM ingest_offset WHERE file = $1",
            F::NAME
        )
        .fetch_optional(&self.pool)
        .await?;
        Ok(row.map_or_else(Cursor::default, |row| Cursor {
            position: row.position as u64,
            file_id: row.file_id,
            head: row.head.unwrap_or_default(),
        }))
    }
}

async fn save_cursor(
    connection: &mut PgConnection,
    file: &str,
    batch: &Batch,
    newest: Option<DateTime<Utc>>,
) -> sqlx::Result<()> {
    // Al empezar otro fichero, la hora del anterior ya no cuenta.
    sqlx::query!(
        "INSERT INTO ingest_offset AS o (file, position, file_id, head, last_data_ts)
         VALUES ($1, $2, $3, $4, $5)
         ON CONFLICT (file) DO UPDATE SET
            position = excluded.position,
            file_id = excluded.file_id,
            head = excluded.head,
            last_data_ts = CASE WHEN $6 THEN excluded.last_data_ts
                ELSE GREATEST(o.last_data_ts, excluded.last_data_ts) END,
            last_read_at = now()",
        file,
        batch.cursor.position as i64,
        batch.cursor.file_id,
        batch.cursor.head,
        newest,
        batch.restarted,
    )
    .execute(connection)
    .await?;
    Ok(())
}

/// Las líneas válidas. Las demás se apuntan en el log y se saltan.
fn parse<F: ContractFile>(validator: &Validator, batch: &Batch) -> Vec<F::Line> {
    let mut valid = Vec::with_capacity(batch.lines.len());
    for (position, bytes) in &batch.lines {
        if bytes.trim_ascii().is_empty() {
            continue;
        }
        match parse_line::<F>(validator, bytes) {
            Ok(line) => valid.push(line),
            Err(reason) => {
                tracing::warn!(file = F::NAME, position, reason, "línea inválida, se salta");
            }
        }
    }
    valid
}

/// El motivo del rechazo no incluye el contenido de la línea, que puede llevar
/// datos de navegación.
fn parse_line<F: ContractFile>(validator: &Validator, bytes: &[u8]) -> Result<F::Line, String> {
    let value: Value = serde_json::from_slice(bytes)
        .map_err(|error| format!("no es JSON (columna {})", error.column()))?;
    if let Some(error) = validator.iter_errors(&value).next() {
        return Err(format!(
            "no cumple el esquema (campo \"{}\", regla {})",
            error.instance_path(),
            error.schema_path()
        ));
    }
    // El esquema deja pasar algún valor imposible, como el mes 13.
    serde_json::from_value(value).map_err(|_| "tiene un valor fuera de rango".into())
}

#[derive(Debug)]
pub enum IngestError {
    File(std::io::Error),
    Database(sqlx::Error),
}

impl fmt::Display for IngestError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::File(error) => write!(f, "no se pudo leer el fichero: {error}"),
            Self::Database(error) => write!(f, "no se pudo guardar en la base de datos: {error}"),
        }
    }
}

impl std::error::Error for IngestError {}

impl From<std::io::Error> for IngestError {
    fn from(error: std::io::Error) -> Self {
        Self::File(error)
    }
}

impl From<sqlx::Error> for IngestError {
    fn from(error: sqlx::Error) -> Self {
        Self::Database(error)
    }
}
