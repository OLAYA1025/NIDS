mod common;

use std::fs::{self, OpenOptions};
use std::io::Write;
use std::path::{Path, PathBuf};

use nids_backend::ingest::{Alerts, FlowAlerts, Ingestor};
use sqlx::PgPool;
use tempfile::TempDir;

const ALERTS: &str = "alerts.jsonl";
const FLOWS: &str = "alerts.flows.jsonl";

fn examples() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../contract/v1/examples")
}

fn example_lines(file: &str) -> Vec<String> {
    let text = fs::read_to_string(examples().join(file)).unwrap();
    text.lines().map(|line| format!("{line}\n")).collect()
}

fn write(dir: &TempDir, file: &str, content: &str) {
    // Como `nids.fakedata`: reescribe el mismo fichero, así que el inodo no cambia.
    fs::write(dir.path().join(file), content).unwrap();
}

fn append(dir: &TempDir, file: &str, content: &str) {
    let path = dir.path().join(file);
    let mut file = OpenOptions::new().append(true).open(path).unwrap();
    file.write_all(content.as_bytes()).unwrap();
}

async fn count(pool: &PgPool, table: &str) -> i64 {
    let sql = format!("SELECT count(*) FROM {table}");
    sqlx::query_scalar(sqlx::AssertSqlSafe(sql))
        .fetch_one(pool)
        .await
        .unwrap()
}

async fn position(pool: &PgPool, file: &str) -> Option<i64> {
    sqlx::query_scalar("SELECT position FROM ingest_offset WHERE file = $1")
        .bind(file)
        .fetch_optional(pool)
        .await
        .unwrap()
}

#[sqlx::test]
async fn ingests_the_contract_examples(pool: PgPool) {
    let alerts = Ingestor::<Alerts>::new(pool.clone(), &examples(), common::lan());
    let flows = Ingestor::<FlowAlerts>::new(pool.clone(), &examples(), common::lan());

    assert_eq!(alerts.ingest_new().await.unwrap().lines, 4);
    assert_eq!(flows.ingest_new().await.unwrap().lines, 84);

    assert_eq!(count(&pool, "alert").await, 4);
    assert_eq!(count(&pool, "flow_alert").await, 84);
    let size = fs::metadata(examples().join(ALERTS)).unwrap().len();
    assert_eq!(position(&pool, ALERTS).await, Some(size as i64));
}

#[sqlx::test]
async fn stores_every_field_of_an_alert(pool: PgPool) {
    let alerts = Ingestor::<Alerts>::new(pool.clone(), &examples(), common::lan());
    alerts.ingest_new().await.unwrap();

    // PostgreSQL compara la fila con la línea original del fichero.
    let original = &example_lines(ALERTS)[3];
    let matches: bool = sqlx::query_scalar(
        "SELECT a.ts = (j->>'ts')::timestamptz
            AND a.label = j->>'label' AND a.role = j->>'role'
            AND a.ip = (j->>'ip')::inet
            AND a.target IS NOT DISTINCT FROM (j->>'target')::inet
            AND a.flows = (j->>'flows')::bigint AND a.peers = (j->>'peers')::bigint
            AND a.confidence = (j->>'confidence')::float8
            AND a.first_ts = (j->>'first_ts')::timestamptz
            AND a.last_ts = (j->>'last_ts')::timestamptz
            AND to_jsonb(a.dst_ports) = j->'dst_ports'
            AND to_jsonb(a.flow_ids) = j->'flow_ids'
            AND a.status = 'nueva'
         FROM (SELECT $1::jsonb AS j) line
         JOIN alert a ON a.alert_id = (j->>'alert_id')::uuid",
    )
    .bind(original)
    .fetch_one(&pool)
    .await
    .unwrap();
    assert!(matches);
}

#[sqlx::test]
async fn stores_every_field_of_a_flow(pool: PgPool) {
    let flows = Ingestor::<FlowAlerts>::new(pool.clone(), &examples(), common::lan());
    flows.ingest_new().await.unwrap();

    let wrong: i64 = sqlx::query_scalar(
        "SELECT count(*) FROM unnest($1::text[]) line
         CROSS JOIN LATERAL (SELECT line::jsonb AS j) parsed
         LEFT JOIN flow_alert f ON f.flow_id = (j->>'flow_id')::uuid
            AND f.ts = (j->>'ts')::timestamptz
            AND f.src_ip = (j->>'src_ip')::inet AND f.src_port = (j->>'src_port')::int
            AND f.dst_ip = (j->>'dst_ip')::inet AND f.dst_port = (j->>'dst_port')::int
            AND f.protocol = (j->>'protocol')::int AND f.label = j->>'label'
            AND f.confidence = (j->>'confidence')::float8
            AND f.alert_id IS NOT DISTINCT FROM (j->>'alert_id')::uuid
         WHERE f.flow_id IS NULL",
    )
    .bind(example_lines(FLOWS))
    .fetch_one(&pool)
    .await
    .unwrap();
    assert_eq!(wrong, 0);
}

#[sqlx::test]
async fn rereading_from_the_start_duplicates_nothing(pool: PgPool) {
    let alerts = Ingestor::<Alerts>::new(pool.clone(), &examples(), common::lan());
    let flows = Ingestor::<FlowAlerts>::new(pool.clone(), &examples(), common::lan());
    alerts.ingest_new().await.unwrap();
    flows.ingest_new().await.unwrap();
    sqlx::query("UPDATE alert SET status = 'revisada'")
        .execute(&pool)
        .await
        .unwrap();
    sqlx::query("DELETE FROM ingest_offset")
        .execute(&pool)
        .await
        .unwrap();

    assert_eq!(alerts.ingest_new().await.unwrap().lines, 4);
    assert_eq!(flows.ingest_new().await.unwrap().lines, 84);

    assert_eq!(count(&pool, "alert").await, 4);
    assert_eq!(count(&pool, "flow_alert").await, 84);
    // Releer tampoco pisa lo que haya decidido la persona.
    assert_eq!(count(&pool, "alert WHERE status = 'revisada'").await, 4);
}

#[sqlx::test]
async fn reads_only_what_is_new(pool: PgPool) {
    let dir = TempDir::new().unwrap();
    let lines = example_lines(ALERTS);
    let alerts = Ingestor::<Alerts>::new(pool.clone(), dir.path(), common::lan());

    write(&dir, ALERTS, &lines[0]);
    assert_eq!(alerts.ingest_new().await.unwrap().lines, 1);
    assert_eq!(alerts.ingest_new().await.unwrap().lines, 0);
    append(&dir, ALERTS, &lines[1]);
    assert_eq!(alerts.ingest_new().await.unwrap().lines, 1);
    assert_eq!(count(&pool, "alert").await, 2);
}

#[sqlx::test]
async fn an_unfinished_last_line_waits(pool: PgPool) {
    let dir = TempDir::new().unwrap();
    let lines = example_lines(ALERTS);
    let (start, rest) = lines[1].split_at(100);
    let alerts = Ingestor::<Alerts>::new(pool.clone(), dir.path(), common::lan());

    write(&dir, ALERTS, &format!("{}{start}", lines[0]));
    assert_eq!(alerts.ingest_new().await.unwrap().lines, 1);
    assert_eq!(position(&pool, ALERTS).await, Some(lines[0].len() as i64));

    // Completa, pero todavía sin el salto de línea.
    append(&dir, ALERTS, rest.trim_end());
    assert_eq!(alerts.ingest_new().await.unwrap().lines, 0);

    append(&dir, ALERTS, "\n");
    assert_eq!(alerts.ingest_new().await.unwrap().lines, 1);
    assert_eq!(count(&pool, "alert").await, 2);
}

#[sqlx::test]
async fn a_shorter_file_is_read_from_the_start(pool: PgPool) {
    let dir = TempDir::new().unwrap();
    let lines = example_lines(ALERTS);
    let alerts = Ingestor::<Alerts>::new(pool.clone(), dir.path(), common::lan());
    write(&dir, ALERTS, &lines[..3].concat());
    alerts.ingest_new().await.unwrap();

    write(&dir, ALERTS, &lines[3]);

    assert_eq!(alerts.ingest_new().await.unwrap().lines, 1);
    assert_eq!(count(&pool, "alert").await, 4);
    assert_eq!(position(&pool, ALERTS).await, Some(lines[3].len() as i64));
}

#[sqlx::test]
async fn an_emptied_file_starts_over(pool: PgPool) {
    let dir = TempDir::new().unwrap();
    let lines = example_lines(ALERTS);
    let alerts = Ingestor::<Alerts>::new(pool.clone(), dir.path(), common::lan());
    write(&dir, ALERTS, &lines[0]);
    alerts.ingest_new().await.unwrap();

    write(&dir, ALERTS, "");

    assert_eq!(alerts.ingest_new().await.unwrap().lines, 0);
    assert_eq!(position(&pool, ALERTS).await, Some(0));
    append(&dir, ALERTS, &lines[1]);
    assert_eq!(alerts.ingest_new().await.unwrap().lines, 1);
    assert_eq!(count(&pool, "alert").await, 2);
}

/// El caso que no ven ni el tamaño ni el inodo: `nids.fakedata` genera otra vez
/// y el fichero nuevo es más largo que lo ya leído.
#[sqlx::test]
async fn a_longer_rewrite_is_read_from_the_start(pool: PgPool) {
    let dir = TempDir::new().unwrap();
    let lines = example_lines(ALERTS);
    let alerts = Ingestor::<Alerts>::new(pool.clone(), dir.path(), common::lan());
    write(&dir, ALERTS, &lines[0]);
    alerts.ingest_new().await.unwrap();

    write(&dir, ALERTS, &lines[1..].concat());

    assert_eq!(alerts.ingest_new().await.unwrap().lines, 3);
    assert_eq!(count(&pool, "alert").await, 4);
}

/// Otro fichero con el mismo nombre (otro inodo) que empieza igual.
#[sqlx::test]
async fn a_swapped_file_is_read_from_the_start(pool: PgPool) {
    let dir = TempDir::new().unwrap();
    let lines = example_lines(ALERTS);
    let alerts = Ingestor::<Alerts>::new(pool.clone(), dir.path(), common::lan());
    write(&dir, ALERTS, &lines[..2].concat());
    alerts.ingest_new().await.unwrap();

    write(
        &dir,
        "nuevo",
        &[&lines[0], &lines[2], &lines[3]]
            .map(|l| l.as_str())
            .concat(),
    );
    fs::rename(dir.path().join(ALERTS), dir.path().join("sesion-1.jsonl")).unwrap();
    fs::rename(dir.path().join("nuevo"), dir.path().join(ALERTS)).unwrap();

    assert_eq!(alerts.ingest_new().await.unwrap().lines, 3);
    assert_eq!(count(&pool, "alert").await, 4);
}

#[sqlx::test]
async fn invalid_lines_are_skipped(pool: PgPool) {
    let dir = TempDir::new().unwrap();
    let lines = example_lines(ALERTS);
    let content = [
        &lines[0],
        "esto no es JSON\n",
        // No cumple el esquema: clase desconocida.
        &lines[1].replace("DDoS", "Benigno"),
        // Cumple el patrón del esquema, pero esa fecha no existe.
        &lines[2].replace("2026-12-03T", "2026-13-45T"),
        // Cumple el esquema, pero no cabe en la columna.
        &lines[2].replace("\"flows\": 20", "\"flows\": 99999999999999999999"),
        "\n",
        &lines[3],
    ]
    .concat();
    write(&dir, ALERTS, &content);
    let alerts = Ingestor::<Alerts>::new(pool.clone(), dir.path(), common::lan());

    assert_eq!(alerts.ingest_new().await.unwrap().lines, 2);

    assert_eq!(count(&pool, "alert").await, 2);
    assert_eq!(position(&pool, ALERTS).await, Some(content.len() as i64));
}

#[sqlx::test]
async fn bytes_that_are_not_utf8_are_skipped(pool: PgPool) {
    let dir = TempDir::new().unwrap();
    let mut content = b"{\"ts\": \"\xff\xfe\"}\n".to_vec();
    content.extend(example_lines(ALERTS)[0].bytes());
    fs::write(dir.path().join(ALERTS), content).unwrap();

    let alerts = Ingestor::<Alerts>::new(pool.clone(), dir.path(), common::lan());
    assert_eq!(alerts.ingest_new().await.unwrap().lines, 1);
}

#[sqlx::test]
async fn unknown_fields_and_windows_line_endings_are_fine(pool: PgPool) {
    let dir = TempDir::new().unwrap();
    let line = example_lines(ALERTS)[0]
        .replacen('{', "{\"campo_nuevo\": [1, 2], ", 1)
        .replace('\n', "\r\n");
    write(&dir, ALERTS, &line);

    let alerts = Ingestor::<Alerts>::new(pool.clone(), dir.path(), common::lan());
    assert_eq!(alerts.ingest_new().await.unwrap().lines, 1);
    assert_eq!(position(&pool, ALERTS).await, Some(line.len() as i64));
}

#[sqlx::test]
async fn a_missing_file_is_waited_for(pool: PgPool) {
    let dir = TempDir::new().unwrap();
    let alerts = Ingestor::<Alerts>::new(pool.clone(), dir.path(), common::lan());

    assert_eq!(alerts.ingest_new().await.unwrap().lines, 0);
    assert_eq!(position(&pool, ALERTS).await, None);

    write(&dir, ALERTS, &example_lines(ALERTS)[0]);
    assert_eq!(alerts.ingest_new().await.unwrap().lines, 1);
}

/// Si fallan las filas, la posición no avanza: no se pierde ninguna línea.
#[sqlx::test]
async fn the_position_moves_only_with_the_rows(pool: PgPool) {
    let alerts = Ingestor::<Alerts>::new(pool.clone(), &examples(), common::lan());
    sqlx::raw_sql("ALTER TABLE alert RENAME TO escondida")
        .execute(&pool)
        .await
        .unwrap();

    assert!(alerts.ingest_new().await.is_err());
    assert_eq!(position(&pool, ALERTS).await, None);

    sqlx::raw_sql("ALTER TABLE escondida RENAME TO alert")
        .execute(&pool)
        .await
        .unwrap();
    assert_eq!(alerts.ingest_new().await.unwrap().lines, 4);
}

/// Un fichero que no cabe en un solo lote se lee entero.
#[sqlx::test]
async fn large_files_are_read_in_batches(pool: PgPool) {
    let dir = TempDir::new().unwrap();
    let line = &example_lines(FLOWS)[0];
    let id = "3f724926-32e4-434c-8b34-8cea9c31b930";
    let content: String = (0..10_000)
        .map(|n| line.replace(id, &format!("3f724926-32e4-434c-8b34-{n:012x}")))
        .collect();
    write(&dir, FLOWS, &content);

    let flows = Ingestor::<FlowAlerts>::new(pool.clone(), dir.path(), common::lan());
    assert_eq!(flows.ingest_new().await.unwrap().lines, 10_000);
    assert_eq!(count(&pool, "flow_alert").await, 10_000);
}

#[sqlx::test]
async fn health_gets_the_newest_data_time(pool: PgPool) {
    let alerts = Ingestor::<Alerts>::new(pool.clone(), &examples(), common::lan());
    alerts.ingest_new().await.unwrap();

    let newest: bool = sqlx::query_scalar(
        "SELECT last_data_ts = '2026-12-03T23:39:16.008Z' FROM ingest_offset WHERE file = $1",
    )
    .bind(ALERTS)
    .fetch_one(&pool)
    .await
    .unwrap();
    assert!(newest);
}
