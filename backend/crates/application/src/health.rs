//! Caso de uso: comprobar la salud del backend (`GET /health`).

use std::sync::Arc;

use async_trait::async_trait;
use nids_domain::health::HealthReport;

use crate::ports::{Clock, DatabaseProbe, IngestProgressReader};

/// Puerto de entrada: lo que el adaptador HTTP puede pedir.
///
/// El handler HTTP depende de este trait, no de `CheckHealth`; así sus tests
/// usan una versión falsa que devuelve el informe que se quiera.
#[async_trait]
pub trait HealthQuery: Send + Sync {
    async fn check(&self) -> HealthReport;
}

/// Implementación del caso de uso.
///
/// `Arc` (contador de referencias atómico) permite que varias tareas
/// compartan el mismo adaptador sin copiarlo: se clona el puntero, no el dato.
pub struct CheckHealth {
    database: Arc<dyn DatabaseProbe>,
    progress: Arc<dyn IngestProgressReader>,
    clock: Arc<dyn Clock>,
}

impl CheckHealth {
    pub fn new(
        database: Arc<dyn DatabaseProbe>,
        progress: Arc<dyn IngestProgressReader>,
        clock: Arc<dyn Clock>,
    ) -> Self {
        Self {
            database,
            progress,
            clock,
        }
    }
}

// Los trait objects (`dyn ...`) no implementan `Debug` por sí solos; se
// implementa a mano para cumplir el lint `missing_debug_implementations`.
impl std::fmt::Debug for CheckHealth {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("CheckHealth").finish_non_exhaustive()
    }
}

#[async_trait]
impl HealthQuery for CheckHealth {
    /// Nunca falla: un error de la base de datos se refleja en el informe
    /// (`database_ok = false`), porque `/health` debe responder justo cuando
    /// algo va mal.
    async fn check(&self) -> HealthReport {
        let now = self.clock.now();
        // `.is_ok()` convierte el `Result` en un `bool`.
        let ping_ok = self.database.ping().await.is_ok();
        // `match` obliga a tratar los dos casos de `Result`: el compilador
        // no deja olvidar el error.
        let (database_ok, progress) = match self.progress.progress().await {
            Ok(p) => (ping_ok, p),
            Err(_) => (false, Vec::new()),
        };
        HealthReport::evaluate(database_ok, progress, now)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::PortError;
    use chrono::{DateTime, TimeZone, Utc};
    use nids_domain::health::{IngestProgress, ServiceStatus};

    struct FixedClock(DateTime<Utc>);
    impl Clock for FixedClock {
        fn now(&self) -> DateTime<Utc> {
            self.0
        }
    }

    struct FakeDb {
        up: bool,
    }
    #[async_trait]
    impl DatabaseProbe for FakeDb {
        async fn ping(&self) -> Result<(), PortError> {
            if self.up {
                Ok(())
            } else {
                Err(PortError::new("sin conexión"))
            }
        }
    }

    struct FakeProgress(Result<Vec<IngestProgress>, ()>);
    #[async_trait]
    impl IngestProgressReader for FakeProgress {
        async fn progress(&self) -> Result<Vec<IngestProgress>, PortError> {
            // `clone()` porque el falso se puede consultar varias veces.
            self.0
                .clone()
                .map_err(|()| PortError::new("consulta fallida"))
        }
    }

    fn noon() -> DateTime<Utc> {
        Utc.with_ymd_and_hms(2026, 12, 10, 12, 0, 0)
            .single()
            .unwrap_or_default()
    }

    fn use_case(db_up: bool, progress: Result<Vec<IngestProgress>, ()>) -> CheckHealth {
        CheckHealth::new(
            Arc::new(FakeDb { up: db_up }),
            Arc::new(FakeProgress(progress)),
            Arc::new(FixedClock(noon())),
        )
    }

    #[tokio::test]
    async fn healthy_when_db_up_and_recent_line() {
        let recent = vec![IngestProgress {
            file: "alerts.jsonl".into(),
            last_line_at: Some(noon() - chrono::TimeDelta::seconds(10)),
        }];
        let report = use_case(true, Ok(recent)).check().await;
        assert_eq!(report.status, ServiceStatus::Ok);
        assert_eq!(report.files.len(), 1);
    }

    #[tokio::test]
    async fn ping_failure_marks_database_down() {
        let report = use_case(false, Ok(vec![])).check().await;
        assert!(!report.database_ok);
        assert_eq!(report.status, ServiceStatus::Degraded);
    }

    #[tokio::test]
    async fn progress_failure_marks_database_down_without_files() {
        let report = use_case(true, Err(())).check().await;
        assert!(!report.database_ok);
        assert!(report.files.is_empty());
    }
}
