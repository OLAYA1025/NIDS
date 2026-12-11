//! API de punta a punta: ingesta de los ejemplos del contrato en una base de
//! datos real y peticiones al mismo router que sirve `main`.
//!
//! Necesitan PostgreSQL: `cargo test -- --include-ignored` con `DATABASE_URL`.

mod common;

use std::collections::HashSet;

use axum::http::StatusCode;
use serde_json::Value;
use sqlx::PgPool;

use common::{TestApp, example_lines};

/// Flujos esperados de una alerta según la regla del contrato: los de su
/// `flow_ids` más los que traen su `alert_id`, sin repetir, y solo los que
/// existen en `alerts.flows.jsonl`.
fn expected_flows(alert_id: &str) -> usize {
    let flows = example_lines("alerts.flows.jsonl");
    let present: HashSet<&str> = flows.iter().filter_map(|f| f["flow_id"].as_str()).collect();
    let alerts = example_lines("alerts.jsonl");
    let mut ids: HashSet<&str> = alerts
        .iter()
        .filter(|a| a["alert_id"] == alert_id)
        .flat_map(|a| a["flow_ids"].as_array().into_iter().flatten())
        .filter_map(Value::as_str)
        .filter(|id| present.contains(id))
        .collect();
    ids.extend(
        flows
            .iter()
            .filter(|f| f["alert_id"] == alert_id)
            .filter_map(|f| f["flow_id"].as_str()),
    );
    ids.len()
}

const WIDE_RANGE: &str = "from=2026-01-01T00:00:00.000Z&to=2027-01-01T00:00:00.000Z";

#[sqlx::test(migrator = "nids_adapter_postgres::MIGRATOR")]
#[ignore = "necesita PostgreSQL (docker compose up -d)"]
async fn alerts_from_the_examples_are_listed_newest_first(pool: PgPool) {
    let app = TestApp::with_examples(pool).await;
    let (status, body) = app.get(&format!("/api/v1/alerts?{WIDE_RANGE}")).await;
    assert_eq!(status, StatusCode::OK, "{body}");
    assert_eq!(body["total"], 4);
    let ts: Vec<&str> = body["items"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(|a| a["ts"].as_str())
        .collect();
    let mut sorted = ts.clone();
    sorted.sort_by(|a, b| b.cmp(a));
    assert_eq!(ts, sorted, "de la más reciente a la más antigua");
}

#[sqlx::test(migrator = "nids_adapter_postgres::MIGRATOR")]
#[ignore = "necesita PostgreSQL (docker compose up -d)"]
async fn alert_filters_work_against_the_database(pool: PgPool) {
    let app = TestApp::with_examples(pool).await;
    let (_, body) = app
        .get(&format!("/api/v1/alerts?{WIDE_RANGE}&label=PortScan"))
        .await;
    assert_eq!(body["total"], 1);
    let (_, body) = app
        .get(&format!("/api/v1/alerts?{WIDE_RANGE}&ip=192.168.50.200"))
        .await;
    assert_eq!(body["total"], 2, "PortScan y DoS desde 192.168.50.200");
    let (_, body) = app
        .get(&format!("/api/v1/alerts?{WIDE_RANGE}&status=revisada"))
        .await;
    assert_eq!(body["total"], 0);
    // Sin rango: las últimas 24 h, y los ejemplos son de 2026-12-03.
    let (_, body) = app.get("/api/v1/alerts").await;
    assert_eq!(body["total"], 0);
}

#[sqlx::test(migrator = "nids_adapter_postgres::MIGRATOR")]
#[ignore = "necesita PostgreSQL (docker compose up -d)"]
async fn alert_flows_are_the_union_from_the_contract(pool: PgPool) {
    let app = TestApp::with_examples(pool).await;
    for alert in example_lines("alerts.jsonl") {
        let id = alert["alert_id"].as_str().unwrap_or_default();
        let (status, body) = app
            .get(&format!("/api/v1/alerts/{id}/flows?page_size=500"))
            .await;
        assert_eq!(status, StatusCode::OK);
        let expected = expected_flows(id);
        assert_eq!(body["total"], expected as u64, "alerta {id}");
        let ids: HashSet<&str> = body["items"]
            .as_array()
            .into_iter()
            .flatten()
            .filter_map(|f| f["flow_id"].as_str())
            .collect();
        assert_eq!(ids.len(), expected, "sin flujos repetidos ({id})");
    }
}

#[sqlx::test(migrator = "nids_adapter_postgres::MIGRATOR")]
#[ignore = "necesita PostgreSQL (docker compose up -d)"]
async fn alert_detail_matches_the_file(pool: PgPool) {
    let app = TestApp::with_examples(pool).await;
    let line = &example_lines("alerts.jsonl")[0];
    let id = line["alert_id"].as_str().unwrap_or_default();
    let (status, body) = app.get(&format!("/api/v1/alerts/{id}")).await;
    assert_eq!(status, StatusCode::OK);
    for field in [
        "ts",
        "label",
        "role",
        "ip",
        "flows",
        "first_ts",
        "last_ts",
        "dst_ports",
        "peers",
        "flow_ids",
    ] {
        assert_eq!(body[field], line[field], "campo {field}");
    }
    assert_eq!(body["status"], "nueva");
}
