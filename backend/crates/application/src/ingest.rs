//! Caso de uso: ingerir las líneas nuevas de un fichero del contrato.
//!
//! Una "vuelta" (`step`) lee lo nuevo desde la posición guardada, lo guarda
//! en la base de datos junto con la nueva posición y devuelve un informe. El
//! bucle que repite las vueltas cada segundo vive en el binario
//! (`nids-backend`), que es quien conoce Tokio y el reloj real.

use std::sync::Arc;

use nids_domain::alert::{AlertRecord, AlertStatus};
use nids_domain::contract::Alert;
use nids_domain::ingest::ContractFile;

use crate::PortError;
use crate::alerts::{AlertNotice, AlertNotifier};
use crate::ports::{Clock, ContractSource, IngestStore, ReadOutcome};

/// Qué pasó en una vuelta.
#[derive(Debug, Clone, PartialEq)]
pub enum StepOutcome {
    /// El fichero no existe todavía: se espera a que aparezca.
    Missing,
    /// No había líneas completas nuevas.
    UpToDate,
    /// Se leyeron líneas. `more` = quedan más listas para leer ya mismo.
    Progress {
        lines: usize,
        inserted: u64,
        invalid: usize,
        restarted: bool,
        more: bool,
        new_alerts: Vec<Alert>,
    },
}

/// Ingiere un fichero concreto del contrato.
pub struct IngestFile {
    file: ContractFile,
    source: Arc<dyn ContractSource>,
    store: Arc<dyn IngestStore>,
    notifier: Arc<dyn AlertNotifier>,
    clock: Arc<dyn Clock>,
}

impl std::fmt::Debug for IngestFile {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("IngestFile")
            .field("file", &self.file)
            .finish()
    }
}

impl IngestFile {
    pub fn new(
        file: ContractFile,
        source: Arc<dyn ContractSource>,
        store: Arc<dyn IngestStore>,
        notifier: Arc<dyn AlertNotifier>,
        clock: Arc<dyn Clock>,
    ) -> Self {
        Self {
            file,
            source,
            store,
            notifier,
            clock,
        }
    }

    pub fn file(&self) -> ContractFile {
        self.file
    }

    /// Una vuelta de ingesta. Las líneas inválidas se registran en el log con
    /// el fichero y la posición, y se saltan: no paran la ingesta.
    pub async fn step(&self) -> Result<StepOutcome, PortError> {
        let file_name = self.file.file_name();
        let cursor = self.store.cursor(self.file).await?;

        let chunk = match self.source.read(self.file, &cursor).await? {
            ReadOutcome::Missing => return Ok(StepOutcome::Missing),
            ReadOutcome::Chunk(chunk) => chunk,
        };

        if chunk.restarted {
            tracing::info!(
                file = file_name,
                "fichero truncado o sustituido: se vuelve a leer desde el principio"
            );
        }
        for bad in &chunk.invalid {
            tracing::warn!(
                file = file_name,
                offset = bad.offset,
                "línea inválida, se salta: {}",
                bad.reason
            );
        }

        // Nada nuevo y la posición no cambia: no hace falta escribir.
        if chunk.lines == 0 && chunk.next == cursor {
            return Ok(StepOutcome::UpToDate);
        }

        let line_seen_at = (chunk.lines > 0).then(|| self.clock.now());
        let outcome = self
            .store
            .commit(self.file, &chunk.next, chunk.batch, line_seen_at)
            .await?;

        // Cada alerta nueva sale por el canal en tiempo real (`alert.created`).
        // Las que ya estaban guardadas (relectura) no se vuelven a anunciar.
        for alert in &outcome.new_alerts {
            self.notifier.publish(AlertNotice::Created(AlertRecord {
                alert: alert.clone(),
                status: AlertStatus::Nueva,
            }));
        }

        Ok(StepOutcome::Progress {
            lines: chunk.lines,
            inserted: outcome.inserted,
            invalid: chunk.invalid.len(),
            restarted: chunk.restarted,
            more: !chunk.at_end,
            new_alerts: outcome.new_alerts,
        })
    }
}

#[cfg(test)]
mod tests {
    use std::sync::Mutex;

    use async_trait::async_trait;
    use chrono::{DateTime, TimeZone, Utc};
    use nids_domain::ingest::{Batch, Cursor, InvalidLine};

    use super::*;
    use crate::ports::{Chunk, CommitOutcome};

    fn t0() -> DateTime<Utc> {
        Utc.with_ymd_and_hms(2026, 12, 10, 12, 0, 0)
            .single()
            .unwrap_or_default()
    }

    struct FixedClock;
    impl Clock for FixedClock {
        fn now(&self) -> DateTime<Utc> {
            t0()
        }
    }

    /// Fuente falsa: devuelve siempre la misma respuesta.
    struct FakeSource(ReadOutcome);
    #[async_trait]
    impl ContractSource for FakeSource {
        async fn read(&self, _: ContractFile, _: &Cursor) -> Result<ReadOutcome, PortError> {
            Ok(self.0.clone())
        }
    }

    type Commit = (Cursor, usize, Option<DateTime<Utc>>);

    /// Almacén falso: recuerda los commits que recibe.
    #[derive(Default)]
    struct FakeStore {
        cursor: Cursor,
        commits: Mutex<Vec<Commit>>,
    }
    #[async_trait]
    impl IngestStore for FakeStore {
        async fn cursor(&self, _: ContractFile) -> Result<Cursor, PortError> {
            Ok(self.cursor.clone())
        }
        async fn commit(
            &self,
            _: ContractFile,
            next: &Cursor,
            batch: Batch,
            seen: Option<DateTime<Utc>>,
        ) -> Result<CommitOutcome, PortError> {
            let n = batch.len();
            if let Ok(mut c) = self.commits.lock() {
                c.push((next.clone(), n, seen));
            }
            Ok(CommitOutcome {
                inserted: n as u64,
                new_alerts: Vec::new(),
            })
        }
    }

    fn chunk(lines: usize, offset: u64, invalid: Vec<InvalidLine>) -> ReadOutcome {
        ReadOutcome::Chunk(Chunk {
            restarted: false,
            next: Cursor {
                offset,
                fingerprint: Some("fp".into()),
            },
            lines,
            batch: Batch::empty(ContractFile::Alerts),
            invalid,
            at_end: true,
        })
    }

    fn use_case(source: ReadOutcome, store: Arc<FakeStore>) -> IngestFile {
        IngestFile::new(
            ContractFile::Alerts,
            Arc::new(FakeSource(source)),
            store,
            Arc::new(crate::alerts::NoNotifier),
            Arc::new(FixedClock),
        )
    }

    fn commits(store: &FakeStore) -> Vec<Commit> {
        store.commits.lock().map(|c| c.clone()).unwrap_or_default()
    }

    #[tokio::test]
    async fn missing_file_commits_nothing() {
        let store = Arc::new(FakeStore::default());
        let out = use_case(ReadOutcome::Missing, store.clone()).step().await;
        assert_eq!(out.ok(), Some(StepOutcome::Missing));
        assert!(commits(&store).is_empty());
    }

    #[tokio::test]
    async fn no_new_lines_commits_nothing() {
        let store = Arc::new(FakeStore {
            cursor: Cursor {
                offset: 10,
                fingerprint: Some("fp".into()),
            },
            ..FakeStore::default()
        });
        let out = use_case(chunk(0, 10, vec![]), store.clone()).step().await;
        assert_eq!(out.ok(), Some(StepOutcome::UpToDate));
        assert!(commits(&store).is_empty());
    }

    #[tokio::test]
    async fn lines_are_committed_with_new_position_and_time() {
        let store = Arc::new(FakeStore::default());
        let out = use_case(chunk(3, 300, vec![]), store.clone()).step().await;
        assert!(matches!(out, Ok(StepOutcome::Progress { lines: 3, .. })));
        let saved = commits(&store);
        assert_eq!(saved.len(), 1);
        assert_eq!(saved[0].0.offset, 300);
        assert_eq!(saved[0].2, Some(t0()));
    }

    #[tokio::test]
    async fn invalid_lines_still_advance_the_position() {
        let store = Arc::new(FakeStore::default());
        let bad = InvalidLine {
            offset: 0,
            reason: "no es JSON".into(),
        };
        let out = use_case(chunk(1, 12, vec![bad]), store.clone())
            .step()
            .await;
        assert!(matches!(
            out,
            Ok(StepOutcome::Progress {
                invalid: 1,
                inserted: 0,
                ..
            })
        ));
        assert_eq!(commits(&store)[0].0.offset, 12);
    }
}
