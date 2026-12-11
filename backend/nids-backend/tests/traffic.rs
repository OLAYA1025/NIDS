//! Tráfico de punta a punta: ingesta de `traffic.flows.jsonl`, resúmenes y
//! las rutas `/traffic/*`. Los valores esperados se calculan aquí mismo a
//! partir del fichero de ejemplo, sin pasar por el código del backend.

mod common;

use std::collections::HashMap;

use axum::http::StatusCode;
use serde_json::Value;
use sqlx::PgPool;

use common::{TestApp, examples_dir};

fn flows() -> Vec<Value> {
    common::example_lines("traffic.flows.jsonl")
}

fn n(v: &Value, key: &str) -> u64 {
    v[key].as_u64().unwrap_or(0)
}

fn in_lan(ip: &str) -> bool {
    ip.starts_with("192.168.50.")
}

/// Rango que cubre todos los ejemplos (horas mínima y máxima, con margen).
fn range() -> String {
    let mut ts: Vec<String> = flows()
        .iter()
        .flat_map(|f| [f["first_ts"].clone(), f["last_ts"].clone()])
        .filter_map(|v| v.as_str().map(str::to_owned))
        .collect();
    ts.sort();
    let first = ts.first().cloned().unwrap_or_default();
    let last = ts.last().cloned().unwrap_or_default();
    // Del principio de la hora del primero a una hora después del último.
    let from = format!("{}:00:00.000Z", &first[..13]);
    let to = chrono::DateTime::parse_from_rfc3339(&last)
        .map(|t| (t + chrono::TimeDelta::hours(1)).to_utc())
        .map(|t| t.format("%Y-%m-%dT%H:00:00.000Z").to_string())
        .unwrap_or_default();
    format!("from={from}&to={to}")
}

#[sqlx::test(migrator = "nids_adapter_postgres::MIGRATOR")]
#[ignore = "necesita PostgreSQL (docker compose up -d)"]
async fn series_adds_up_to_the_in_scope_flows(pool: PgPool) {
    let app = TestApp::with_examples(pool).await;
    let expected: u64 = flows()
        .iter()
        .filter(|f| f["in_scope"] == true)
        .map(|f| n(f, "src2dst_bytes") + n(f, "dst2src_bytes"))
        .sum();

    for step in ["minute", "hour"] {
        let (status, body) = app
            .get(&format!("/api/v1/traffic/series?{}&step={step}", range()))
            .await;
        assert_eq!(status, StatusCode::OK, "{body}");
        let points = body["points"].as_array().cloned().unwrap_or_default();
        let total: u64 = points.iter().map(|p| n(p, "total_bytes")).sum();
        assert_eq!(total, expected, "step={step}");
        let up: u64 = points.iter().map(|p| n(p, "up_bytes")).sum();
        let down: u64 = points.iter().map(|p| n(p, "down_bytes")).sum();
        assert_eq!(up + down, expected);
    }
}

#[sqlx::test(migrator = "nids_adapter_postgres::MIGRATOR")]
#[ignore = "necesita PostgreSQL (docker compose up -d)"]
async fn reading_the_file_twice_does_not_double_the_summaries(pool: PgPool) {
    let app = TestApp::with_examples(pool.clone()).await;
    let uri = format!("/api/v1/traffic/series?{}&step=hour", range());
    let before = app.get(&uri).await.1;
    // Se olvida la posición del fichero: la ingesta lo relee entero.
    sqlx::query("DELETE FROM ingest_offset")
        .execute(&pool)
        .await
        .unwrap_or_default();
    app.ingest(&examples_dir()).await;
    let after = app.get(&uri).await.1;
    assert_eq!(before, after);
    let count: i64 = sqlx::query_scalar("SELECT count(*) FROM traffic_flow")
        .fetch_one(&pool)
        .await
        .unwrap_or(0);
    assert_eq!(count, i64::try_from(flows().len()).unwrap_or(-1));
}

#[sqlx::test(migrator = "nids_adapter_postgres::MIGRATOR")]
#[ignore = "necesita PostgreSQL (docker compose up -d)"]
async fn top_hosts_match_the_lan_endpoints(pool: PgPool) {
    let app = TestApp::with_examples(pool).await;
    // Bytes por IP de la LAN, contando cada extremo que es de la LAN.
    let mut expected: HashMap<String, u64> = HashMap::new();
    for f in flows().iter().filter(|f| f["in_scope"] == true) {
        let bytes = n(f, "src2dst_bytes") + n(f, "dst2src_bytes");
        for end in ["src_ip", "dst_ip"] {
            let ip = f[end].as_str().unwrap_or_default();
            if in_lan(ip) {
                *expected.entry(ip.to_owned()).or_default() += bytes;
            }
        }
    }
    let (status, body) = app
        .get(&format!(
            "/api/v1/traffic/top-hosts?{}&page_size=500",
            range()
        ))
        .await;
    assert_eq!(status, StatusCode::OK, "{body}");
    let items = body["items"].as_array().cloned().unwrap_or_default();
    let mut got: HashMap<String, u64> = HashMap::new();
    for h in &items {
        *got.entry(h["ip"].as_str().unwrap_or_default().to_owned())
            .or_default() += n(h, "total_bytes");
    }
    assert_eq!(got, expected);
    // Ordenados de más a menos.
    let totals: Vec<u64> = items.iter().map(|h| n(h, "total_bytes")).collect();
    assert!(totals.windows(2).all(|w| w[0] >= w[1]), "{totals:?}");
}

#[sqlx::test(migrator = "nids_adapter_postgres::MIGRATOR")]
#[ignore = "necesita PostgreSQL (docker compose up -d)"]
async fn conversations_count_every_in_scope_flow_once(pool: PgPool) {
    let app = TestApp::with_examples(pool).await;
    let in_scope = flows().iter().filter(|f| f["in_scope"] == true).count();
    let (status, body) = app
        .get(&format!(
            "/api/v1/traffic/top-conversations?{}&page_size=500",
            range()
        ))
        .await;
    assert_eq!(status, StatusCode::OK, "{body}");
    let items = body["items"].as_array().cloned().unwrap_or_default();
    let counted: u64 = items.iter().map(|c| n(c, "flows")).sum();
    assert_eq!(counted, u64::try_from(in_scope).unwrap_or(0));
    assert_eq!(n(&body, "total"), u64::try_from(items.len()).unwrap_or(0));
    // La paginación respeta el total.
    let (_, page2) = app
        .get(&format!(
            "/api/v1/traffic/top-conversations?{}&page_size=1&page=2",
            range()
        ))
        .await;
    assert_eq!(page2["items"].as_array().map(Vec::len), Some(1));
    assert_eq!(page2["total"], body["total"]);
}
