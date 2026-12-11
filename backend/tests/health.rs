use std::time::Duration;

use axum::body::{Body, to_bytes};
use axum::http::{Request, StatusCode};
use nids_backend::api;
use serde_json::{Value, json};
use sqlx::PgPool;
use sqlx::postgres::PgPoolOptions;
use tower::ServiceExt;

async fn get_health(pool: PgPool) -> (StatusCode, Value) {
    let request = Request::get("/api/v1/health").body(Body::empty()).unwrap();
    let response = api::router(pool).oneshot(request).await.unwrap();
    let status = response.status();
    let body = to_bytes(response.into_body(), usize::MAX).await.unwrap();
    (status, serde_json::from_slice(&body).unwrap_or(Value::Null))
}

#[sqlx::test]
async fn lists_every_ingested_file_before_reading_anything(pool: PgPool) {
    let (status, body) = get_health(pool).await;

    assert_eq!(status, StatusCode::OK);
    assert_eq!(body["status"], "ok");
    assert_eq!(body["database"], "ok");
    let files: Vec<_> = body["ingest"]
        .as_array()
        .unwrap()
        .iter()
        .map(|entry| entry["file"].as_str().unwrap())
        .collect();
    // `alerts.lowconf.jsonl` no está: el backend lo ignora en esta fase.
    assert_eq!(
        files,
        [
            "alerts.jsonl",
            "alerts.flows.jsonl",
            "traffic.flows.jsonl",
            "dns.jsonl",
            "leases.jsonl"
        ]
    );
    assert_eq!(body["ingest"][0]["last_data_ts"], Value::Null);
    assert_eq!(body["ingest"][0]["last_read_at"], Value::Null);
}

#[sqlx::test]
async fn reports_the_last_data_read_from_each_file(pool: PgPool) {
    sqlx::raw_sql(
        "INSERT INTO ingest_offset (file, position, last_data_ts, last_read_at)
         VALUES ('dns.jsonl', 10, '2026-12-03T18:20:05.123Z', '2026-12-03T18:20:06.000456Z')",
    )
    .execute(&pool)
    .await
    .unwrap();

    let (_, body) = get_health(pool).await;

    assert_eq!(
        body["ingest"][3],
        json!({
            "file": "dns.jsonl",
            "last_data_ts": "2026-12-03T18:20:05.123Z",
            "last_read_at": "2026-12-03T18:20:06.000Z"
        })
    );
}

#[tokio::test]
async fn says_so_when_the_database_is_down() {
    // Nada escucha en el puerto 1.
    let pool = PgPoolOptions::new()
        .acquire_timeout(Duration::from_millis(500))
        .connect_lazy("postgres://nadie@127.0.0.1:1/nada")
        .unwrap();

    let (status, body) = get_health(pool).await;

    assert_eq!(status, StatusCode::OK);
    assert_eq!(
        body,
        json!({"status": "error", "database": "error", "ingest": []})
    );
}
