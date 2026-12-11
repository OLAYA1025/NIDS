//! Cuánto se conserva cada dato, y la limpieza diaria que lo aplica.
//!
//! Las alertas, su historial, sus flujos y los dispositivos no se borran nunca.

use std::time::Duration;

use chrono::{DateTime, TimeDelta, Utc};
use sqlx::PgPool;

/// Flujos y consultas DNS. La ingesta no carga nada más viejo: al releer un
/// fichero, un flujo ya borrado se sumaría otra vez a los resúmenes.
pub const RAW: TimeDelta = TimeDelta::days(7);
pub const MINUTE_SUMMARIES: TimeDelta = TimeDelta::days(30);
const HOUR_SUMMARIES: TimeDelta = TimeDelta::days(365);

const EVERY: Duration = Duration::from_secs(24 * 60 * 60);
const RETRY: Duration = Duration::from_secs(10 * 60);

/// Limpia al arrancar y una vez al día. Dura lo que dure el programa.
pub fn spawn(pool: PgPool) {
    tokio::spawn(async move {
        loop {
            let wait = match purge(&pool, Utc::now()).await {
                Ok(rows) => {
                    tracing::info!(rows, "limpieza diaria hecha");
                    EVERY
                }
                Err(error) => {
                    tracing::error!(%error, "falló la limpieza diaria; se reintentará");
                    RETRY
                }
            };
            tokio::time::sleep(wait).await;
        }
    });
}

/// Borra lo que haya caducado a la hora `now` y devuelve cuántas filas eran.
pub async fn purge(pool: &PgPool, now: DateTime<Utc>) -> sqlx::Result<u64> {
    let flows = sqlx::query!("DELETE FROM traffic_flow WHERE last_ts < $1", now - RAW)
        .execute(pool)
        .await?;
    let queries = sqlx::query!("DELETE FROM dns_query WHERE ts < $1", now - RAW)
        .execute(pool)
        .await?;
    let summaries = sqlx::query!(
        "DELETE FROM traffic_summary
         WHERE (step = 'minute' AND ts < $1) OR (step = 'hour' AND ts < $2)",
        now - MINUTE_SUMMARIES,
        now - HOUR_SUMMARIES
    )
    .execute(pool)
    .await?;
    Ok(flows.rows_affected() + queries.rows_affected() + summaries.rows_affected())
}
