//! Ingesta completa (ficheros reales -> caso de uso -> PostgreSQL).
//!
//! Necesitan PostgreSQL: `cargo test -- --include-ignored` con `DATABASE_URL`.
//! `#[sqlx::test]` crea una base de datos nueva y vacía para cada test.

use std::path::{Path, PathBuf};
use std::sync::Arc;

use nids_adapter_files::JsonlDirectory;
use nids_adapter_postgres::PgStore;
use nids_application::ingest::{IngestFile, StepOutcome};
use nids_application::ports::SystemClock;
use nids_domain::ingest::ContractFile;
use sqlx::PgPool;

fn examples_dir() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../../../contract/v1/examples")
}

/// Repite vueltas hasta que no quede nada por leer. Devuelve las filas nuevas.
async fn ingest_all(pool: &PgPool, dir: &Path, file: ContractFile) -> u64 {
    let source = match JsonlDirectory::new(dir) {
        Ok(s) => Arc::new(s.with_max_chunk(2048)),
        Err(e) => panic!("{e}"),
    };
    let store = Arc::new(PgStore::new(pool.clone()));
    let use_case = IngestFile::new(
        file,
        source,
        store,
        Arc::new(nids_application::alerts::NoNotifier),
        Arc::new(SystemClock),
    );
    let mut inserted = 0;
    for _ in 0..1000 {
        match use_case.step().await {
            Ok(StepOutcome::Progress {
                inserted: n, more, ..
            }) => {
                inserted += n;
                if !more {
                    break;
                }
            }
            Ok(_) => break,
            Err(e) => panic!("fallo de ingesta: {e}"),
        }
    }
    inserted
}

async fn count(pool: &PgPool, table: &str) -> i64 {
    // El nombre de tabla es una constante de los tests, no viene de fuera.
    let sql = sqlx::AssertSqlSafe(format!("SELECT count(*) FROM {table}"));
    match sqlx::query_scalar::<_, i64>(sql).fetch_one(pool).await {
        Ok(n) => n,
        Err(e) => panic!("{e}"),
    }
}

#[sqlx::test(migrator = "nids_adapter_postgres::MIGRATOR")]
#[ignore = "necesita PostgreSQL (docker compose up -d)"]
async fn examples_are_ingested_once_even_if_read_twice(pool: PgPool) {
    let dir = examples_dir();
    assert_eq!(ingest_all(&pool, &dir, ContractFile::Alerts).await, 4);
    assert_eq!(ingest_all(&pool, &dir, ContractFile::AlertFlows).await, 84);

    // Simula un reinicio que olvida las posiciones: todo se relee.
    let _ = sqlx::query("DELETE FROM ingest_offset")
        .execute(&pool)
        .await;
    assert_eq!(ingest_all(&pool, &dir, ContractFile::Alerts).await, 0);
    assert_eq!(ingest_all(&pool, &dir, ContractFile::AlertFlows).await, 0);

    assert_eq!(count(&pool, "alert").await, 4);
    assert_eq!(count(&pool, "flow_alert").await, 84);
    assert_eq!(count(&pool, "ingest_offset").await, 2);
}

#[sqlx::test(migrator = "nids_adapter_postgres::MIGRATOR")]
#[ignore = "necesita PostgreSQL (docker compose up -d)"]
async fn alert_fields_are_stored_as_in_the_file(pool: PgPool) {
    ingest_all(&pool, &examples_dir(), ContractFile::Alerts).await;
    let row: (String, String, String, Vec<i32>, i32, String) = match sqlx::query_as(
        "SELECT label, role, host(ip), dst_ports, cardinality(flow_ids), status
         FROM alert WHERE alert_id = 'd8ae93fb-d978-473a-9563-d56dc887417c'",
    )
    .fetch_one(&pool)
    .await
    {
        Ok(r) => r,
        Err(e) => panic!("{e}"),
    };
    assert_eq!(row.0, "PortScan");
    assert_eq!(row.1, "origen");
    assert_eq!(row.2, "192.168.50.200");
    assert_eq!(row.3[0], 19);
    assert_eq!(row.4, 20);
    assert_eq!(row.5, "nueva");
}

#[sqlx::test(migrator = "nids_adapter_postgres::MIGRATOR")]
#[ignore = "necesita PostgreSQL (docker compose up -d)"]
async fn replaced_file_loses_nothing_and_duplicates_nothing(pool: PgPool) {
    let text =
        std::fs::read_to_string(examples_dir().join("alerts.flows.jsonl")).unwrap_or_default();
    let lines: Vec<String> = text.lines().take(5).map(|l| format!("{l}\n")).collect();
    let tmp = match tempfile::tempdir() {
        Ok(t) => t,
        Err(e) => panic!("{e}"),
    };
    let path = tmp.path().join("alerts.flows.jsonl");

    let _ = std::fs::write(&path, lines[..3].concat());
    assert_eq!(
        ingest_all(&pool, tmp.path(), ContractFile::AlertFlows).await,
        3
    );

    // Otro fichero con el mismo nombre: comparte 2 flujos y trae 2 nuevos.
    let _ = std::fs::write(&path, lines[1..].concat());
    assert_eq!(
        ingest_all(&pool, tmp.path(), ContractFile::AlertFlows).await,
        2
    );
    assert_eq!(count(&pool, "flow_alert").await, 5);
}

#[sqlx::test(migrator = "nids_adapter_postgres::MIGRATOR")]
#[ignore = "necesita PostgreSQL (docker compose up -d)"]
async fn health_progress_shows_the_ingested_files(pool: PgPool) {
    use nids_application::ports::IngestProgressReader;
    ingest_all(&pool, &examples_dir(), ContractFile::Alerts).await;
    let progress = match PgStore::new(pool).progress().await {
        Ok(p) => p,
        Err(e) => panic!("{e}"),
    };
    assert_eq!(progress.len(), 1);
    assert_eq!(progress[0].file, "alerts.jsonl");
    assert!(progress[0].last_line_at.is_some());
}
