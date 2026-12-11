//! DNS, concesiones, inventario, destinos, resumen, exportación,
//! enriquecimiento y retención, de punta a punta sobre los ejemplos.

mod common;

use std::collections::{HashMap, HashSet};
use std::net::IpAddr;
use std::sync::Arc;

use axum::body::Body;
use axum::http::header::COOKIE;
use axum::http::{Request, StatusCode};
use chrono::{TimeZone, Utc};
use http_body_util::BodyExt;
use nids_application::network::{IpInfoSource, VendorSource};
use nids_domain::network::IpInfo;
use serde_json::{Value, json};
use sqlx::PgPool;
use tower::ServiceExt;

use common::{TestApp, examples_dir};

/// Todos los ejemplos son del 3 de diciembre de 2026.
const RANGE: &str = "from=2026-12-03T00:00:00.000Z&to=2026-12-04T00:00:00.000Z";

fn lines(file: &str) -> Vec<Value> {
    common::example_lines(file)
}

fn bytes_of(f: &Value) -> u64 {
    f["src2dst_bytes"].as_u64().unwrap_or(0) + f["dst2src_bytes"].as_u64().unwrap_or(0)
}

async fn count(pool: &PgPool, table: &str) -> i64 {
    sqlx::query_scalar(sqlx::AssertSqlSafe(format!("SELECT count(*) FROM {table}")))
        .fetch_one(pool)
        .await
        .unwrap_or(-1)
}

#[sqlx::test(migrator = "nids_adapter_postgres::MIGRATOR")]
#[ignore = "necesita PostgreSQL (docker compose up -d)"]
async fn dns_and_leases_are_ingested_once(pool: PgPool) {
    let app = TestApp::with_examples(pool.clone()).await;
    let dns = i64::try_from(lines("dns.jsonl").len()).unwrap_or(-1);
    let leases = i64::try_from(lines("leases.jsonl").len()).unwrap_or(-1);
    assert_eq!(count(&pool, "dns_query").await, dns);
    assert_eq!(count(&pool, "lease_event").await, leases);
    let devices_before = app.get("/api/v1/devices?page_size=500").await.1;

    // Se olvidan las posiciones: todo se relee y nada se duplica.
    sqlx::query("DELETE FROM ingest_offset")
        .execute(&pool)
        .await
        .unwrap_or_default();
    app.ingest(&examples_dir()).await;
    assert_eq!(count(&pool, "dns_query").await, dns);
    assert_eq!(count(&pool, "lease_event").await, leases);
    let devices_after = app.get("/api/v1/devices?page_size=500").await.1;
    assert_eq!(devices_before, devices_after, "total_bytes no se duplica");
}

#[sqlx::test(migrator = "nids_adapter_postgres::MIGRATOR")]
#[ignore = "necesita PostgreSQL (docker compose up -d)"]
async fn inventory_joins_leases_and_traffic(pool: PgPool) {
    let app = TestApp::with_examples(pool).await;
    let (status, body) = app.get("/api/v1/devices?page_size=500").await;
    assert_eq!(status, StatusCode::OK, "{body}");
    let items = body["items"].as_array().cloned().unwrap_or_default();
    let macs: HashSet<String> = items
        .iter()
        .filter_map(|d| d["mac"].as_str().map(str::to_owned))
        .collect();
    // Todas las MACs de las concesiones están en el inventario.
    for lease in lines("leases.jsonl") {
        let mac = lease["mac"].as_str().unwrap_or_default();
        assert!(macs.contains(mac), "falta {mac}");
    }

    let (status, galaxy) = app.get("/api/v1/devices/00:16:32:4a:7e:15").await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(galaxy["hostname"], "Galaxy-A54");
    assert_eq!(galaxy["vendor"], "desconocido");
    let (_, iphone) = app.get("/api/v1/devices/7a:3f:c2:91:0d:44").await;
    assert_eq!(iphone["vendor"], "aleatoria");
    assert_eq!(iphone["vendor_kind"], "aleatoria");

    // Bytes del inventario = bytes de sus flujos en alcance.
    let mut expected: HashMap<String, u64> = HashMap::new();
    for f in lines("traffic.flows.jsonl") {
        if f["in_scope"] != true {
            continue;
        }
        for (ip, mac) in [("src_ip", "src_mac"), ("dst_ip", "dst_mac")] {
            if f[ip]
                .as_str()
                .unwrap_or_default()
                .starts_with("192.168.50.")
            {
                *expected
                    .entry(f[mac].as_str().unwrap_or_default().to_owned())
                    .or_default() += bytes_of(&f);
            }
        }
    }
    for d in &items {
        let mac = d["mac"].as_str().unwrap_or_default();
        assert_eq!(
            d["total_bytes"].as_u64().unwrap_or(0),
            expected.get(mac).copied().unwrap_or(0),
            "{mac}"
        );
    }
}

#[sqlx::test(migrator = "nids_adapter_postgres::MIGRATOR")]
#[ignore = "necesita PostgreSQL (docker compose up -d)"]
async fn device_details_are_filtered_to_the_device(pool: PgPool) {
    let app = TestApp::with_examples(pool).await;
    let mac = "00:16:32:4a:7e:15";
    let base = format!("/api/v1/devices/{mac}");
    let ip = app.get(&base).await.1["ip"]
        .as_str()
        .unwrap_or_default()
        .to_owned();

    let (status, domains) = app.get(&format!("{base}/domains?{RANGE}")).await;
    assert_eq!(status, StatusCode::OK, "{domains}");
    let expected: usize = lines("dns.jsonl")
        .iter()
        .filter(|d| d["client_ip"] == ip.as_str())
        .map(|d| d["qname"].as_str().unwrap_or_default().to_owned())
        .collect::<HashSet<_>>()
        .len();
    assert_eq!(domains["total"].as_u64(), u64::try_from(expected).ok());

    let (status, convs) = app.get(&format!("{base}/conversations?{RANGE}")).await;
    assert_eq!(status, StatusCode::OK);
    for c in convs["items"].as_array().cloned().unwrap_or_default() {
        assert!(
            c["src_ip"] == ip.as_str() || c["dst_ip"] == ip.as_str(),
            "{c}"
        );
    }

    let (status, series) = app.get(&format!("{base}/traffic?{RANGE}&step=hour")).await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(series["points"].as_array().map(Vec::len), Some(24));

    let (status, alerts) = app.get(&format!("{base}/alerts?{RANGE}")).await;
    assert_eq!(status, StatusCode::OK);
    for a in alerts["items"].as_array().cloned().unwrap_or_default() {
        assert!(a["ip"] == ip.as_str() || a["target"] == ip.as_str(), "{a}");
    }
}

#[sqlx::test(migrator = "nids_adapter_postgres::MIGRATOR")]
#[ignore = "necesita PostgreSQL (docker compose up -d)"]
async fn domains_are_ranked_by_queries(pool: PgPool) {
    let app = TestApp::with_examples(pool).await;
    let (status, body) = app
        .get(&format!("/api/v1/destinations/domains?{RANGE}"))
        .await;
    assert_eq!(status, StatusCode::OK, "{body}");
    let mut counts: HashMap<String, u64> = HashMap::new();
    for d in lines("dns.jsonl") {
        *counts
            .entry(d["qname"].as_str().unwrap_or_default().to_owned())
            .or_default() += 1;
    }
    let top = counts.values().max().copied().unwrap_or(0);
    assert_eq!(body["items"][0]["queries"].as_u64(), Some(top));
    assert_eq!(body["total"].as_u64(), u64::try_from(counts.len()).ok());
}

#[sqlx::test(migrator = "nids_adapter_postgres::MIGRATOR")]
#[ignore = "necesita PostgreSQL (docker compose up -d)"]
async fn overview_counts_the_examples(pool: PgPool) {
    let app = TestApp::with_examples(pool).await;
    let (status, body) = app.get(&format!("/api/v1/overview?{RANGE}")).await;
    assert_eq!(status, StatusCode::OK, "{body}");
    let alerts = u64::try_from(lines("alerts.jsonl").len()).unwrap_or(0);
    assert_eq!(body["attacks"].as_u64(), Some(alerts));
    assert_eq!(body["new_alerts"].as_u64(), Some(alerts));
    assert_eq!(body["pending_alerts"].as_u64(), Some(alerts));
    let in_scope: u64 = lines("traffic.flows.jsonl")
        .iter()
        .filter(|f| f["in_scope"] == true)
        .map(bytes_of)
        .sum();
    assert_eq!(body["total_bytes"].as_u64(), Some(in_scope));
    assert!(body["active_devices"].as_u64().unwrap_or(0) > 0);
}

#[sqlx::test(migrator = "nids_adapter_postgres::MIGRATOR")]
#[ignore = "necesita PostgreSQL (docker compose up -d)"]
async fn export_has_only_reviewed_alerts_with_flows(pool: PgPool) {
    let app = TestApp::with_examples(pool).await;
    let first = lines("alerts.jsonl")
        .first()
        .and_then(|a| a["alert_id"].as_str().map(str::to_owned))
        .unwrap_or_default();
    app.send_json(
        "PATCH",
        &format!("/api/v1/alerts/{first}"),
        json!({"status": "falsa_alarma", "note": "prueba"}),
    )
    .await;

    let request = Request::get(format!("/api/v1/alerts/export?{RANGE}"))
        .header(COOKIE, &app.cookie)
        .body(Body::empty())
        .unwrap_or_default();
    let response = match app.router.clone().oneshot(request).await {
        Ok(r) => r,
        Err(never) => match never {},
    };
    assert_eq!(response.status(), StatusCode::OK);
    let bytes = response
        .into_body()
        .collect()
        .await
        .map(|b| b.to_bytes())
        .unwrap_or_default();
    let text = String::from_utf8_lossy(&bytes).to_string();
    let exported: Vec<Value> = text
        .lines()
        .filter_map(|l| serde_json::from_str(l).ok())
        .collect();
    assert_eq!(exported.len(), 1, "{text}");
    assert_eq!(exported[0]["alert_id"], first.as_str());
    assert_eq!(exported[0]["status"], "falsa_alarma");
    assert_eq!(exported[0]["events"][0]["note"], "prueba");
    // Los mismos flujos que la ruta de flujos de la alerta.
    let (_, flows) = app
        .get(&format!("/api/v1/alerts/{first}/flows?page_size=500"))
        .await;
    assert_eq!(
        exported[0]["flows"].as_array().map(Vec::len),
        flows["items"].as_array().map(Vec::len)
    );
}

/// Base de países falsa: todo es de España, salvo las IPs de Google.
struct FakeGeo;

impl IpInfoSource for FakeGeo {
    fn lookup(&self, ip: IpAddr) -> IpInfo {
        let google = ip.to_string().starts_with("142.250.");
        IpInfo {
            country: Some(if google { "US" } else { "ES" }.into()),
            asn: Some(if google { 15169 } else { 3352 }),
            as_org: Some(if google { "GOOGLE" } else { "TELEFONICA" }.into()),
        }
    }
}

struct FakeVendors;

impl VendorSource for FakeVendors {
    fn vendor(&self, oui: [u8; 3]) -> Option<String> {
        (oui == [0x00, 0x16, 0x32]).then(|| "Samsung Electronics".into())
    }
}

#[sqlx::test(migrator = "nids_adapter_postgres::MIGRATOR")]
#[ignore = "necesita PostgreSQL (docker compose up -d)"]
async fn enrichment_fills_countries_asns_and_vendors(pool: PgPool) {
    let mut app = TestApp::with_examples(pool).await;
    // Antes de enriquecer: todo desconocido.
    let (_, before) = app
        .get(&format!("/api/v1/destinations/countries?{RANGE}"))
        .await;
    assert_eq!(before["items"][0]["country"], "desconocido");
    assert_eq!(before["total"], 1);

    app.components = app
        .components
        .clone()
        .with_enrichment(Some(Arc::new(FakeGeo)), Some(Arc::new(FakeVendors)));
    app.router = app.components.router();
    let task = app
        .components
        .enrichment()
        .unwrap_or_else(|| panic!("con base, hay tarea"));
    while task.step().await.unwrap_or(0) > 0 {}

    let (_, countries) = app
        .get(&format!("/api/v1/destinations/countries?{RANGE}"))
        .await;
    let names: HashSet<String> = countries["items"]
        .as_array()
        .cloned()
        .unwrap_or_default()
        .iter()
        .filter_map(|c| c["country"].as_str().map(str::to_owned))
        .collect();
    assert!(
        names.contains("US") && !names.contains("desconocido"),
        "{names:?}"
    );
    let (_, asns) = app.get(&format!("/api/v1/destinations/asns?{RANGE}")).await;
    let has_google = asns["items"]
        .as_array()
        .cloned()
        .unwrap_or_default()
        .iter()
        .any(|a| a["as_org"] == "GOOGLE" && a["asn"] == 15169);
    assert!(has_google, "{asns}");
    let (_, galaxy) = app.get("/api/v1/devices/00:16:32:4a:7e:15").await;
    assert_eq!(galaxy["vendor"], "Samsung Electronics");
}

#[sqlx::test(migrator = "nids_adapter_postgres::MIGRATOR")]
#[ignore = "necesita PostgreSQL (docker compose up -d)"]
async fn retention_deletes_old_raw_data_but_keeps_alerts_and_devices(pool: PgPool) {
    let app = TestApp::with_examples(pool.clone()).await;
    let devices = count(&pool, "device").await;
    let hours_before = count(&pool, "traffic_total WHERE step = 'hour'").await;

    // Como si fuera 10 días después: caen los flujos y el DNS (7 días), pero
    // no los resúmenes por minuto (30 días) ni por hora (1 año).
    let store = app.components.store.clone();
    let later = Utc
        .with_ymd_and_hms(2026, 12, 13, 23, 59, 0)
        .single()
        .unwrap_or_default();
    let report = nids_application::network::RetentionStore::purge(&*store, later)
        .await
        .unwrap_or_else(|e| panic!("{e}"));
    assert!(report.traffic_flows > 0 && report.dns_queries > 0);
    assert_eq!(count(&pool, "traffic_flow").await, 0);
    assert_eq!(count(&pool, "dns_query").await, 0);
    assert_eq!(report.minute_rows, 0);
    assert_eq!(
        count(&pool, "traffic_total WHERE step = 'hour'").await,
        hours_before
    );
    // Lo que se guarda siempre sigue ahí.
    assert_eq!(
        count(&pool, "alert").await,
        i64::try_from(lines("alerts.jsonl").len()).unwrap_or(-1)
    );
    assert_eq!(count(&pool, "device").await, devices);
    assert!(count(&pool, "flow_alert").await > 0);
}
