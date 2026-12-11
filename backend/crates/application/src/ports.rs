//! Puertos de salida: lo que la aplicación pide a la infraestructura.

use async_trait::async_trait;
use chrono::{DateTime, Utc};
use nids_domain::contract::Alert;
use nids_domain::health::IngestProgress;
use nids_domain::ingest::{Batch, ContractFile, Cursor, InvalidLine};

use crate::PortError;

/// Comprueba que la base de datos responde.
///
/// `#[async_trait]` permite métodos `async` en un trait que luego se usa como
/// `dyn DatabaseProbe` (un objeto cuyo tipo concreto se decide al arrancar).
/// `Send + Sync` exige que se pueda compartir entre las tareas de Tokio.
#[async_trait]
pub trait DatabaseProbe: Send + Sync {
    async fn ping(&self) -> Result<(), PortError>;
}

/// Lee el progreso de la ingesta de cada fichero (tabla `ingest_offset`).
#[async_trait]
pub trait IngestProgressReader: Send + Sync {
    async fn progress(&self) -> Result<Vec<IngestProgress>, PortError>;
}

/// Reloj. Es un puerto para que los tests puedan fijar la hora.
pub trait Clock: Send + Sync {
    fn now(&self) -> DateTime<Utc>;
}

/// Reloj real del sistema.
#[derive(Debug, Clone, Copy, Default)]
pub struct SystemClock;

impl Clock for SystemClock {
    fn now(&self) -> DateTime<Utc> {
        Utc::now()
    }
}

/// Lo que devuelve una lectura de un fichero del contrato.
#[derive(Debug, Clone, PartialEq)]
pub enum ReadOutcome {
    /// El fichero aún no existe (por ejemplo, `nids.collect` no está en marcha).
    Missing,
    Chunk(Chunk),
}

/// Un trozo de un fichero: solo líneas completas (terminadas en `\n`).
#[derive(Debug, Clone, PartialEq)]
pub struct Chunk {
    /// `true` si el fichero se ha truncado o sustituido y se lee desde el principio.
    pub restarted: bool,
    /// Posición tras la última línea completa leída. Es la que se guarda.
    pub next: Cursor,
    /// Líneas completas leídas (válidas e inválidas).
    pub lines: usize,
    pub batch: Batch,
    pub invalid: Vec<InvalidLine>,
    /// `false` si quedan más líneas completas por leer ya mismo.
    pub at_end: bool,
}

/// Lee líneas nuevas de los ficheros del contrato (adaptador de ficheros).
#[async_trait]
pub trait ContractSource: Send + Sync {
    async fn read(&self, file: ContractFile, from: &Cursor) -> Result<ReadOutcome, PortError>;
}

/// Resultado de guardar un lote.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct CommitOutcome {
    /// Filas nuevas (las repetidas no cuentan).
    pub inserted: u64,
    /// Alertas agregadas que no estaban guardadas antes de este lote.
    pub new_alerts: Vec<Alert>,
}

/// Guarda lo leído y la posición, en una sola transacción.
#[async_trait]
pub trait IngestStore: Send + Sync {
    /// Posición guardada del fichero; `Cursor::start()` si nunca se ha leído.
    async fn cursor(&self, file: ContractFile) -> Result<Cursor, PortError>;

    /// Inserta el lote sin duplicar (idempotente) y guarda `next` en la misma
    /// transacción: o se guarda todo o nada. `line_seen_at` es la hora a la
    /// que se leyó alguna línea, para `/health`; `None` si no hubo líneas.
    async fn commit(
        &self,
        file: ContractFile,
        next: &Cursor,
        batch: Batch,
        line_seen_at: Option<DateTime<Utc>>,
    ) -> Result<CommitOutcome, PortError>;
}
