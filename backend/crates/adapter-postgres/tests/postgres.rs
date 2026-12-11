//! Tests contra un PostgreSQL real.
//!
//! Necesitan la base de datos de `docker compose up -d` y `DATABASE_URL`
//! (en `.env`). Por eso llevan `#[ignore]`: `cargo test` los salta y
//! `cargo test -- --include-ignored` los ejecuta. `#[sqlx::test]` crea una base
//! de datos nueva y vacía para cada test, le aplica las migraciones y la borra
//! al terminar.

use chrono::{TimeZone, Utc};
use nids_adapter_postgres::PgStore;
use nids_application::ports::{DatabaseProbe, IngestProgressReader};
use sqlx::PgPool;

#[sqlx::test(migrator = "nids_adapter_postgres::MIGRATOR")]
#[ignore = "necesita PostgreSQL (docker compose up -d)"]
async fn ping_succeeds(pool: PgPool) {
    let store = PgStore::new(pool);
    assert!(store.ping().await.is_ok());
}

#[sqlx::test(migrator = "nids_adapter_postgres::MIGRATOR")]
#[ignore = "necesita PostgreSQL (docker compose up -d)"]
async fn progress_is_empty_on_new_database(pool: PgPool) {
    let store = PgStore::new(pool);
    let progress = store.progress().await.map_err(|e| e.to_string());
    assert_eq!(progress, Ok(vec![]));
}

#[sqlx::test(migrator = "nids_adapter_postgres::MIGRATOR")]
#[ignore = "necesita PostgreSQL (docker compose up -d)"]
async fn progress_lists_files_in_name_order(pool: PgPool) -> sqlx::Result<()> {
    let t = Utc.with_ymd_and_hms(2026, 12, 10, 12, 0, 0).single();
    sqlx::query("INSERT INTO ingest_offset (file_name, last_line_at) VALUES ($1, $2), ($3, NULL)")
        .bind("traffic.flows.jsonl")
        .bind(t)
        .bind("alerts.jsonl")
        .execute(&pool)
        .await?;

    let progress = PgStore::new(pool)
        .progress()
        .await
        .map_err(|e| e.to_string());
    let progress = progress.unwrap_or_default();
    let names: Vec<&str> = progress.iter().map(|p| p.file.as_str()).collect();
    assert_eq!(names, ["alerts.jsonl", "traffic.flows.jsonl"]);
    assert_eq!(progress[0].last_line_at, None);
    assert_eq!(progress[1].last_line_at, t);
    Ok(())
}
