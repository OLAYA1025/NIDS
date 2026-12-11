//! Puertos de salida: lo que la aplicación pide a la infraestructura.

use async_trait::async_trait;
use chrono::{DateTime, Utc};
use nids_domain::health::IngestProgress;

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
