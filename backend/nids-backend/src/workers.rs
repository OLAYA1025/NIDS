//! Tareas en segundo plano: los bucles que repiten los casos de uso.
//!
//! `tokio::spawn` lanza una tarea que corre a la vez que el servidor HTTP. Una
//! tarea de Tokio es muy ligera (no es un hilo del sistema): puede haber
//! miles. Si falla una vuelta, se registra y se reintenta; la tarea no muere.

use std::time::Duration;

use nids_application::ingest::{IngestFile, StepOutcome};
use nids_application::network::{EnrichIps, Retention};
use tokio::task::JoinHandle;

/// Cada cuánto se mira si hay líneas nuevas (lo pide la guía: cada segundo).
const POLL: Duration = Duration::from_secs(1);
/// Espera tras un error (por ejemplo, PostgreSQL reiniciándose).
const RETRY: Duration = Duration::from_secs(5);

/// Lanza el bucle de ingesta de un fichero.
pub fn spawn_ingest(use_case: IngestFile) -> JoinHandle<()> {
    tokio::spawn(async move {
        let file = use_case.file().file_name();
        let mut waiting_for_file = false;
        loop {
            match use_case.step().await {
                Ok(StepOutcome::Missing) => {
                    // Se avisa una sola vez, no cada segundo.
                    if !waiting_for_file {
                        tracing::info!(file, "el fichero aún no existe; se espera a que aparezca");
                        waiting_for_file = true;
                    }
                    tokio::time::sleep(POLL).await;
                }
                Ok(StepOutcome::UpToDate) => {
                    waiting_for_file = false;
                    tokio::time::sleep(POLL).await;
                }
                Ok(StepOutcome::Progress {
                    lines,
                    inserted,
                    more,
                    new_alerts,
                    ..
                }) => {
                    waiting_for_file = false;
                    tracing::debug!(file, lines, inserted, "líneas ingeridas");
                    for alert in &new_alerts {
                        tracing::info!(
                            alert_id = %alert.alert_id,
                            label = %alert.label,
                            ip = %alert.ip,
                            "alerta nueva"
                        );
                    }
                    // Si quedan líneas listas (un fichero grande), seguir sin
                    // esperar; si no, esperar a la próxima vuelta.
                    if !more {
                        tokio::time::sleep(POLL).await;
                    }
                }
                Err(e) => {
                    tracing::warn!(file, "fallo en la ingesta, se reintenta en 5 s: {e}");
                    tokio::time::sleep(RETRY).await;
                }
            }
        }
    })
}

/// Cada cuánto se buscan IPs externas nuevas para enriquecer.
const ENRICH_EVERY: Duration = Duration::from_secs(10);
/// La retención corre al arrancar y luego una vez al día.
const RETENTION_EVERY: Duration = Duration::from_secs(24 * 60 * 60);

/// Lanza el bucle que rellena la caché de país y ASN.
pub fn spawn_enrichment(use_case: EnrichIps) -> JoinHandle<()> {
    tokio::spawn(async move {
        loop {
            match use_case.step().await {
                // Si había trabajo, seguir enseguida con el siguiente lote.
                Ok(n) if n > 0 => tracing::debug!(ips = n, "IPs enriquecidas"),
                Ok(_) => tokio::time::sleep(ENRICH_EVERY).await,
                Err(e) => {
                    tracing::warn!("fallo al enriquecer IPs, se reintenta: {e}");
                    tokio::time::sleep(RETRY).await;
                }
            }
        }
    })
}

/// Lanza la tarea diaria de retención.
pub fn spawn_retention(use_case: Retention) -> JoinHandle<()> {
    tokio::spawn(async move {
        loop {
            match use_case.run().await {
                Ok(r) => tracing::info!(
                    traffic_flows = r.traffic_flows,
                    dns_queries = r.dns_queries,
                    minute_rows = r.minute_rows,
                    hour_rows = r.hour_rows,
                    sessions = r.sessions,
                    "retención: datos antiguos borrados"
                ),
                Err(e) => tracing::warn!("fallo en la retención; se reintenta mañana: {e}"),
            }
            tokio::time::sleep(RETENTION_EVERY).await;
        }
    })
}
