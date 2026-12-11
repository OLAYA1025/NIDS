//! Los dispositivos de la red: inventario, lo que hace cada uno y la limpieza diaria.

mod common;

use std::fs;
use std::path::Path;

use axum::http::StatusCode;
use chrono::{DateTime, TimeDelta, Utc};
use common::{LAPTOP, PHONE, ROUTER, WEB, base, flow, iso};
use nids_backend::ingest::{Alerts, ContractFile, DnsQueries, Ingested, Ingestor, Leases, Traffic};
use nids_backend::retention;
use serde_json::{Value, json};
use sqlx::PgPool;
use tempfile::TempDir;

const PHONE_MAC: &str = "02:00:00:00:00:20";
const LAPTOP_MAC: &str = "00:16:32:00:00:30";
const ROUTER_MAC: &str = "02:00:00:00:00:01";

async fn ingest<F: ContractFile>(pool: &PgPool, lines: &[Value]) -> Ingested {
    let dir = TempDir::new().unwrap();
    let text: String = lines.iter().map(|line| format!("{line}\n")).collect();
    fs::write(dir.path().join(F::NAME), text).unwrap();
    let ingestor = Ingestor::<F>::new(pool.clone(), dir.path(), common::lan());
    ingestor.ingest_new().await.unwrap()
}

fn at(seconds: i64) -> DateTime<Utc> {
    base() + TimeDelta::seconds(seconds)
}

fn lease(seconds: i64, event: &str, mac: &str, ip: &str, hostname: Option<&str>) -> Value {
    json!({
        "ts": iso(at(seconds)), "event": event, "mac": mac, "ip": ip,
        "hostname": hostname, "expires": null
    })
}

fn query(seconds: i64, client: &str, qname: &str) -> Value {
    json!({
        "ts": iso(at(seconds)), "client_ip": client, "qname": qname, "qtype": "A",
        "answers": [WEB, "2001:db8::1"], "cached": false, "result": "respuesta"
    })
}

/// Un flujo con las MACs de sus extremos.
fn flow_between(
    src: (&str, &str),
    dst: (&str, &str),
    seconds: (i64, i64),
    bytes: (i64, i64),
) -> Value {
    let mut flow = flow(src.1, dst.1, seconds, bytes);
    flow["src_mac"] = src.0.into();
    flow["dst_mac"] = dst.0.into();
    flow
}

async fn get(pool: &PgPool, path: &str) -> Value {
    let (status, body) = common::get(pool, &format!("/api/v1{path}")).await;
    assert_eq!(status, StatusCode::OK, "{path}: {body}");
    body
}

async fn count(pool: &PgPool, table: &str) -> i64 {
    let sql = format!("SELECT count(*) FROM {table}");
    sqlx::query_scalar(sqlx::AssertSqlSafe(sql))
        .fetch_one(pool)
        .await
        .unwrap()
}

#[sqlx::test]
async fn the_inventory_joins_leases_and_traffic(pool: PgPool) {
    let phone = (PHONE_MAC, PHONE);
    let laptop = (LAPTOP_MAC, LAPTOP);
    let web = (ROUTER_MAC, WEB);
    ingest::<Leases>(
        &pool,
        &[
            lease(0, "alta", PHONE_MAC, PHONE, Some("movil")),
            // Renovar sin decir el nombre no lo borra.
            lease(60, "renovacion", PHONE_MAC, PHONE, None),
        ],
    )
    .await;
    let mut unanswered = flow_between(
        phone,
        ("02:00:00:00:00:99", "192.168.50.99"),
        (0, 1),
        (60, 0),
    );
    unanswered["dst2src_packets"] = 0.into();
    let mut broadcast = flow_between(
        laptop,
        ("ff:ff:ff:ff:ff:ff", "192.168.50.255"),
        (300, 301),
        (500, 0),
    );
    broadcast["dst2src_packets"] = 0.into();
    broadcast["in_scope"] = false.into();
    ingest::<Traffic>(
        &pool,
        &[
            flow_between(phone, web, (90, 120), (10, 100)),
            // Sin concesión DHCP también es un dispositivo: tiene la IP fija.
            flow_between(phone, laptop, (10, 20), (7, 3)),
            flow_between(phone, (ROUTER_MAC, ROUTER), (0, 1), (1, 2)),
            unanswered,
            broadcast,
        ],
    )
    .await;

    let devices = get(&pool, "/devices").await;

    assert_eq!(devices["total"], 2);
    assert_eq!(
        devices["items"],
        json!([
            {
                "mac": LAPTOP_MAC, "ip": LAPTOP, "hostname": null, "vendor": null,
                "random_mac": false,
                "first_seen": iso(at(10)), "last_seen": iso(at(301)),
                "up_bytes": 3, "down_bytes": 7, "total_bytes": 10
            },
            {
                "mac": PHONE_MAC, "ip": PHONE, "hostname": "movil", "vendor": null,
                "random_mac": true,
                "first_seen": iso(at(0)), "last_seen": iso(at(120)),
                "up_bytes": 78, "down_bytes": 105, "total_bytes": 183
            }
        ])
    );
    // Lo mismo que dice su gráfico.
    let path = format!("/devices/{PHONE_MAC}/traffic?step=hour");
    let series = get(&pool, &path).await;
    let sum = |key: &str| -> i64 {
        let items = series["items"].as_array().unwrap().iter();
        items.map(|item| item[key].as_i64().unwrap()).sum()
    };
    assert_eq!((sum("up_bytes"), sum("down_bytes")), (78, 105));
}

#[sqlx::test]
async fn a_reused_ip_does_not_mix_two_devices(pool: PgPool) {
    const SHARED: &str = "192.168.50.77";
    let web = (ROUTER_MAC, WEB);
    ingest::<Leases>(
        &pool,
        &[
            lease(0, "alta", PHONE_MAC, SHARED, Some("movil")),
            lease(1800, "baja", PHONE_MAC, SHARED, Some("movil")),
            lease(2000, "alta", LAPTOP_MAC, SHARED, Some("portatil")),
            lease(2500, "alta", PHONE_MAC, PHONE, Some("movil")),
        ],
    )
    .await;
    ingest::<Traffic>(
        &pool,
        &[
            flow_between((PHONE_MAC, SHARED), web, (100, 110), (1, 10)),
            flow_between((LAPTOP_MAC, SHARED), web, (2100, 2110), (2, 20)),
            flow_between((PHONE_MAC, PHONE), web, (2600, 2610), (4, 40)),
        ],
    )
    .await;
    ingest::<DnsQueries>(
        &pool,
        &[
            query(99, SHARED, "movil.example"),
            query(2099, SHARED, "portatil.example"),
            query(2599, PHONE, "movil.example"),
        ],
    )
    .await;
    let examples = Path::new(env!("CARGO_MANIFEST_DIR")).join("../contract/v1/examples");
    let alerts = Ingestor::<Alerts>::new(pool.clone(), &examples, common::lan());
    alerts.ingest_new().await.unwrap();
    for (label, ts) in [("PortScan", at(200)), ("DoS", at(2200))] {
        sqlx::query("UPDATE alert SET ip = $1::inet, ts = $2 WHERE label = $3")
            .bind(SHARED)
            .bind(ts)
            .bind(label)
            .execute(&pool)
            .await
            .unwrap();
    }

    for (mac, bytes, pairs, domain, queries, label) in [
        (PHONE_MAC, 55, 2, "movil.example", 2, "PortScan"),
        (LAPTOP_MAC, 22, 1, "portatil.example", 1, "DoS"),
    ] {
        let hours = get(&pool, &format!("/devices/{mac}/traffic?step=hour")).await;
        let items = hours["items"].as_array().unwrap().iter();
        let total: i64 = items
            .map(|i| i["up_bytes"].as_i64().unwrap() + i["down_bytes"].as_i64().unwrap())
            .sum();
        assert_eq!(total, bytes, "{mac}");

        let conversations = get(&pool, &format!("/devices/{mac}/conversations")).await;
        assert_eq!(conversations["total"], pairs, "{mac}");
        assert_eq!(conversations["items"].as_array().unwrap().len(), pairs);

        let domains = get(&pool, &format!("/devices/{mac}/domains")).await;
        assert_eq!(domains["total"], 1, "{mac}");
        assert_eq!(domains["items"][0]["domain"], domain);
        assert_eq!(domains["items"][0]["queries"], queries);

        let alerts = get(&pool, &format!("/devices/{mac}/alerts")).await;
        assert_eq!(alerts["total"], 1, "{mac}");
        assert_eq!(alerts["items"][0]["label"], label);
    }
    let phone = get(&pool, &format!("/devices/{PHONE_MAC}")).await;
    assert_eq!(phone["ip"], PHONE);
    assert_eq!(
        phone["addresses"],
        json!([
            {"ip": PHONE, "since": iso(at(2500)), "until": null},
            {"ip": SHARED, "since": iso(at(0)), "until": iso(at(2000))}
        ])
    );
}

#[sqlx::test]
async fn reading_everything_twice_changes_nothing(pool: PgPool) {
    let leases = [
        lease(0, "alta", PHONE_MAC, LAPTOP, Some("viejo")),
        lease(100, "alta", PHONE_MAC, PHONE, Some("nuevo")),
    ];
    let queries = [query(5, PHONE, "a.example"), query(6, PHONE, "a.example")];
    let flows = [
        // Se lee después, pero es de antes: adelanta el comienzo.
        flow_between((PHONE_MAC, LAPTOP), (ROUTER_MAC, WEB), (-60, -50), (1, 1)),
        flow_between((PHONE_MAC, PHONE), (ROUTER_MAC, WEB), (120, 130), (1, 1)),
    ];
    let path = format!("/devices/{PHONE_MAC}");
    let mut seen = Vec::new();
    for _ in 0..2 {
        ingest::<Leases>(&pool, &leases).await;
        ingest::<DnsQueries>(&pool, &queries).await;
        ingest::<Traffic>(&pool, &flows).await;
        let domains = get(&pool, &format!("{path}/domains")).await;
        seen.push((
            get(&pool, &path).await,
            domains,
            count(&pool, "dns_query").await,
        ));
    }

    assert_eq!(seen[0], seen[1]);
    let (device, domains, stored) = &seen[0];
    assert_eq!(*stored, 2);
    assert_eq!(
        domains["total"], 0,
        "cuando preguntó, esa IP aún no era suya"
    );
    assert_eq!(
        (&device["ip"], &device["hostname"]),
        (&json!(PHONE), &json!("nuevo"))
    );
    assert_eq!(
        device["addresses"],
        json!([
            {"ip": PHONE, "since": iso(at(100)), "until": null},
            {"ip": LAPTOP, "since": iso(at(-60)), "until": null}
        ])
    );
}

#[sqlx::test]
async fn domains_are_ranked_by_queries(pool: PgPool) {
    ingest::<Leases>(&pool, &[lease(0, "alta", PHONE_MAC, PHONE, None)]).await;
    let mut other_type = query(13, PHONE, "b.example");
    other_type["qtype"] = "AAAA".into();
    ingest::<DnsQueries>(
        &pool,
        &[
            query(10, PHONE, "a.example"),
            query(11, PHONE, "b.example"),
            // Las mayúsculas no importan en un dominio.
            query(12, PHONE, "B.Example"),
            other_type,
            query(14, LAPTOP, "a.example"),
        ],
    )
    .await;

    let path = format!("/devices/{PHONE_MAC}/domains?page_size=1");
    let domains = get(&pool, &path).await;

    assert_eq!(domains["total"], 2);
    assert_eq!(
        domains["items"],
        json!([{"domain": "b.example", "queries": 3, "last_ts": iso(at(13))}])
    );
    let later = get(&pool, &format!("{path}&from={}", iso(at(13)))).await;
    assert_eq!(later["items"][0]["queries"], 1);
}

#[sqlx::test]
async fn hostile_names_cannot_block_the_ingest(pool: PgPool) {
    let queries = [
        query(1, PHONE, "nulo\u{0}.example"),
        query(2, PHONE, &"x".repeat(5000)),
        query(3, PHONE, "'; DROP TABLE dns_query; --"),
    ];
    assert_eq!(ingest::<DnsQueries>(&pool, &queries).await.lines, 1);
    let leases = [
        lease(1, "alta", PHONE_MAC, PHONE, Some("nulo\u{0}")),
        lease(2, "alta", LAPTOP_MAC, LAPTOP, Some("<script>")),
    ];
    assert_eq!(ingest::<Leases>(&pool, &leases).await.lines, 1);
    assert_eq!(count(&pool, "dns_query").await, 1);
    assert_eq!(
        get(&pool, "/devices").await["items"][0]["hostname"],
        "<script>"
    );
}

#[sqlx::test]
async fn macs_are_checked(pool: PgPool) {
    ingest::<Leases>(&pool, &[lease(0, "alta", LAPTOP_MAC, LAPTOP, None)]).await;
    // Se aceptan los formatos habituales.
    for mac in [LAPTOP_MAC, "00:16:32:00:00:30", "00-16-32-00-00-30"] {
        let device = get(&pool, &format!("/devices/{}", mac.to_uppercase())).await;
        assert_eq!(device["mac"], LAPTOP_MAC);
    }
    for route in ["", "/traffic", "/conversations", "/domains", "/alerts"] {
        for (mac, status) in [
            (PHONE_MAC, StatusCode::NOT_FOUND),
            ("portatil", StatusCode::BAD_REQUEST),
            ("00:16:32:00:00:3", StatusCode::BAD_REQUEST),
        ] {
            let path = format!("/api/v1/devices/{mac}{route}");
            assert_eq!(common::get(&pool, &path).await.0, status, "{path}");
        }
    }
}

#[sqlx::test]
async fn the_inventory_can_be_filtered_by_date(pool: PgPool) {
    ingest::<Leases>(
        &pool,
        &[
            lease(0, "alta", PHONE_MAC, PHONE, None),
            lease(100, "alta", LAPTOP_MAC, LAPTOP, None),
        ],
    )
    .await;
    let from = get(&pool, &format!("/devices?from={}", iso(at(50)))).await;
    assert_eq!(
        (&from["total"], &from["items"][0]["mac"]),
        (&json!(1), &json!(LAPTOP_MAC))
    );
    let to = get(&pool, &format!("/devices?to={}", iso(at(50)))).await;
    assert_eq!(
        (&to["total"], &to["items"][0]["mac"]),
        (&json!(1), &json!(PHONE_MAC))
    );
}

#[sqlx::test]
async fn ingests_the_contract_examples(pool: PgPool) {
    let examples = Path::new(env!("CARGO_MANIFEST_DIR")).join("../contract/v1/examples");
    let yesterday = (Utc::now() - TimeDelta::days(1))
        .format("%Y-%m-%d")
        .to_string();
    let read = |file: &str| -> Vec<Value> {
        let text = fs::read_to_string(examples.join(file)).unwrap();
        let text = text.replace("2026-12-03T", &format!("{yesterday}T"));
        let lines = text.lines().map(|line| serde_json::from_str(line).unwrap());
        lines.collect()
    };

    assert_eq!(
        ingest::<Leases>(&pool, &read("leases.jsonl")).await.lines,
        23
    );
    assert_eq!(
        ingest::<DnsQueries>(&pool, &read("dns.jsonl")).await.lines,
        15
    );

    assert_eq!(get(&pool, "/devices").await["total"], 8);
    assert_eq!(count(&pool, "dns_query").await, 15);
}

#[sqlx::test]
async fn the_daily_cleanup_respects_each_deadline(pool: PgPool) {
    let web = (ROUTER_MAC, WEB);
    ingest::<Traffic>(
        &pool,
        &[flow_between((PHONE_MAC, PHONE), web, (0, 1), (10, 100))],
    )
    .await;
    ingest::<DnsQueries>(&pool, &[query(0, PHONE, "a.example")]).await;
    let examples = Path::new(env!("CARGO_MANIFEST_DIR")).join("../contract/v1/examples");
    let alerts = Ingestor::<Alerts>::new(pool.clone(), &examples, common::lan());
    alerts.ingest_new().await.unwrap();
    let summaries =
        async |step: &str| count(&pool, &format!("traffic_summary WHERE step = '{step}'")).await;

    let after = |days| at(0) + TimeDelta::days(days) + TimeDelta::hours(2);
    for (days, flows, minutes, hours) in [
        (6, 1, 1, 1),
        (7, 0, 1, 1),
        (29, 0, 1, 1),
        (30, 0, 0, 1),
        (364, 0, 0, 1),
        (365, 0, 0, 0),
    ] {
        retention::purge(&pool, after(days)).await.unwrap();
        assert_eq!(count(&pool, "traffic_flow").await, flows, "día {days}");
        assert_eq!(count(&pool, "dns_query").await, flows, "día {days}");
        assert_eq!(summaries("minute").await, minutes, "día {days}");
        assert_eq!(summaries("hour").await, hours, "día {days}");
    }
    assert_eq!(count(&pool, "alert").await, 4);
    let device = get(&pool, &format!("/devices/{PHONE_MAC}")).await;
    assert_eq!(device["total_bytes"], 110, "el total no baja");
}

#[sqlx::test]
async fn queries_older_than_a_week_are_skipped(pool: PgPool) {
    let queries = [
        query(-8 * 86_400, PHONE, "viejo.example"),
        query(0, PHONE, "a.example"),
    ];
    let ingested = ingest::<DnsQueries>(&pool, &queries).await;
    assert_eq!((ingested.lines, ingested.expired), (2, 1));
    assert_eq!(count(&pool, "dns_query").await, 1);
}
