//! Los destinos externos y los datos que se añaden a las IPs y a las MACs.

mod common;

use std::fs;
use std::path::Path;
use std::sync::Arc;

use axum::http::StatusCode;
use chrono::TimeDelta;
use common::mmdb::{self, Field};
use common::{COOKIE, LAPTOP, PHONE, ROUTER, WEB, base, flow, iso, send};
use nids_backend::api;
use nids_backend::enrichment::Enrichment;
use nids_backend::events::AlertEvents;
use nids_backend::ingest::{ContractFile, DnsQueries, Ingestor, Leases, Traffic};
use serde_json::{Value, json};
use sqlx::PgPool;
use tempfile::TempDir;

const OTHER: &str = "198.51.100.7";
const UNKNOWN: &str = "192.0.2.1";

async fn ingest<F: ContractFile>(pool: &PgPool, lines: &[Value]) {
    let dir = TempDir::new().unwrap();
    let text: String = lines.iter().map(|line| format!("{line}\n")).collect();
    fs::write(dir.path().join(F::NAME), text).unwrap();
    let ingestor = Ingestor::<F>::new(pool.clone(), dir.path(), common::lan());
    assert_eq!(ingestor.ingest_new().await.unwrap().lines, lines.len());
}

fn databases(dir: &Path) -> Enrichment {
    let country = |code, names| {
        let country = vec![
            ("iso_code", Field::Text(code)),
            ("names", Field::Map(names)),
        ];
        Field::Map(vec![("country", Field::Map(country))])
    };
    let spain = || {
        let names = vec![("en", Field::Text("Spain")), ("es", Field::Text("España"))];
        country("ES", names)
    };
    let countries = mmdb::build(&[
        ("203.0.113.0/24", spain()),
        ("2001:db8::/32", spain()),
        // Si la base no trae el nombre en español, vale el inglés.
        (
            "198.51.100.0/24",
            country("US", vec![("en", Field::Text("United States"))]),
        ),
    ]);
    let asn = |number, name| {
        Field::Map(vec![
            ("autonomous_system_number", Field::Number(number)),
            ("autonomous_system_organization", Field::Text(name)),
        ])
    };
    let asns = mmdb::build(&[
        ("203.0.113.0/24", asn(64500, "Ejemplo SA")),
        ("198.51.100.0/24", asn(64501, "Example Inc")),
    ]);
    let paths = ["paises.mmdb", "asn.mmdb", "oui.csv"].map(|name| dir.join(name));
    fs::write(&paths[0], countries).unwrap();
    fs::write(&paths[1], asns).unwrap();
    fs::write(&paths[2], "MA-L,001632,\"Samsung, Ltd\",Seoul\n").unwrap();
    Enrichment::load(Some(&paths[0]), Some(&paths[1]), Some(&paths[2]))
}

async fn get(pool: &PgPool, enrichment: Enrichment, path: &str) -> Value {
    common::sign_in(pool).await;
    let events = AlertEvents::default();
    let app = api::router(pool.clone(), events, common::lan(), Arc::new(enrichment));
    let path = format!("/api/v1{path}");
    let reply = send(&app, "GET", &path, Some(COOKIE), None).await;
    assert_eq!(reply.status, StatusCode::OK, "{}", reply.body);
    reply.body
}

async fn some_traffic(pool: &PgPool) {
    ingest::<Traffic>(
        pool,
        &[
            flow(PHONE, WEB, (0, 1), (10, 100)),
            flow(PHONE, "203.0.113.99", (0, 1), (1, 1)),
            // Quien inicia es de fuera: la subida sigue siendo lo que sale de la red.
            flow(OTHER, LAPTOP, (0, 1), (1000, 5)),
            flow(PHONE, UNKNOWN, (0, 1), (2, 2)),
            flow(PHONE, "2001:db8::1", (0, 1), (3, 4)),
            // Nada de esto está en Internet.
            flow(PHONE, LAPTOP, (0, 1), (9999, 9999)),
            flow(PHONE, ROUTER, (0, 1), (9999, 9999)),
            flow(PHONE, "10.0.0.5", (0, 1), (9999, 9999)),
            flow("fe80::1", "fe80::2", (0, 1), (9999, 9999)),
            flow("fd00::1", "fd00::2", (0, 1), (9999, 9999)),
        ],
    )
    .await;
}

#[sqlx::test]
async fn countries_are_ranked_by_bytes(pool: PgPool) {
    some_traffic(&pool).await;
    let dir = TempDir::new().unwrap();

    let countries = get(&pool, databases(dir.path()), "/destinations/countries").await;

    assert_eq!(countries["total"], 3);
    assert_eq!(
        countries["items"],
        json!([
            {"code": "US", "name": "United States", "ips": 1,
             "up_bytes": 5, "down_bytes": 1000, "total_bytes": 1005},
            {"code": "ES", "name": "España", "ips": 3,
             "up_bytes": 14, "down_bytes": 105, "total_bytes": 119},
            {"code": null, "name": null, "ips": 1,
             "up_bytes": 2, "down_bytes": 2, "total_bytes": 4}
        ])
    );
}

#[sqlx::test]
async fn asns_are_ranked_by_bytes(pool: PgPool) {
    some_traffic(&pool).await;
    let dir = TempDir::new().unwrap();

    let path = "/destinations/asns?page=2&page_size=2";
    let asns = get(&pool, databases(dir.path()), path).await;

    // La segunda página: primero van Example Inc (1005) y Ejemplo SA (112).
    assert_eq!(asns["total"], 3);
    assert_eq!(
        asns["items"],
        json!([
            {"asn": null, "organization": null, "ips": 2,
             "up_bytes": 5, "down_bytes": 6, "total_bytes": 11}
        ])
    );
    let first = get(&pool, databases(dir.path()), "/destinations/asns").await;
    assert_eq!(first["items"][1]["asn"], 64500);
    assert_eq!(first["items"][1]["organization"], "Ejemplo SA");
}

#[sqlx::test]
async fn without_databases_everything_is_unknown(pool: PgPool) {
    some_traffic(&pool).await;
    let dir = TempDir::new().unwrap();
    let broken = dir.path().join("rota.mmdb");
    fs::write(&broken, "esto no es una base").unwrap();
    let missing = dir.path().join("no-existe");

    for enrichment in [
        Enrichment::default(),
        // Un fichero roto o que no está tampoco impide arrancar.
        Enrichment::load(Some(&broken), Some(&missing), Some(&missing)),
    ] {
        let countries = get(&pool, enrichment, "/destinations/countries").await;
        assert_eq!(countries["total"], 1);
        assert_eq!(countries["items"][0]["code"], Value::Null);
        assert_eq!(countries["items"][0]["total_bytes"], 1005 + 119 + 4);
    }
    let asns = get(&pool, Enrichment::default(), "/destinations/asns").await;
    assert_eq!(asns["items"][0]["ips"], 5);
}

#[sqlx::test]
async fn vendors_come_from_the_mac(pool: PgPool) {
    let lease = |mac: &str, ip: &str| {
        json!({
            "ts": iso(base()), "event": "alta", "mac": mac, "ip": ip,
            "hostname": null, "expires": null
        })
    };
    let leases = [
        lease("00:16:32:00:00:30", LAPTOP),
        lease("02:00:00:00:00:20", PHONE),
    ];
    ingest::<Leases>(&pool, &leases).await;
    let dir = TempDir::new().unwrap();

    let devices = get(&pool, databases(dir.path()), "/devices").await;

    assert_eq!(devices["items"][0]["vendor"], "Samsung, Ltd");
    assert_eq!(devices["items"][1]["vendor"], Value::Null);
    let path = "/devices/00:16:32:00:00:30";
    let device = get(&pool, databases(dir.path()), path).await;
    assert_eq!(device["vendor"], "Samsung, Ltd");
}

#[sqlx::test]
async fn domains_count_queries_and_devices(pool: PgPool) {
    let query = |seconds, client: &str, qname: &str| {
        json!({
            "ts": iso(base() + TimeDelta::seconds(seconds)), "client_ip": client,
            "qname": qname, "qtype": "A", "answers": [], "cached": false, "result": "nodata"
        })
    };
    let lease = |seconds, ip: &str| {
        json!({
            "ts": iso(base() + TimeDelta::seconds(seconds)), "event": "alta",
            "mac": "02:00:00:00:00:20", "ip": ip, "hostname": null, "expires": null
        })
    };
    // El móvil cambia de IP, pero sigue siendo el mismo. El otro no está en el inventario.
    ingest::<Leases>(&pool, &[lease(0, PHONE), lease(100, "192.168.50.21")]).await;
    ingest::<DnsQueries>(
        &pool,
        &[
            query(10, PHONE, "a.example"),
            query(110, "192.168.50.21", "A.example"),
            query(120, LAPTOP, "a.example"),
            query(130, PHONE, "b.example"),
        ],
    )
    .await;

    let domains = get(&pool, Enrichment::default(), "/destinations/domains").await;

    assert_eq!(domains["total"], 2);
    assert_eq!(
        domains["items"][0],
        json!({
            "domain": "a.example", "queries": 3, "devices": 2,
            "last_ts": iso(base() + TimeDelta::seconds(120))
        })
    );
    let path = "/destinations/domains?page=2&page_size=1";
    let second = get(&pool, Enrichment::default(), path).await;
    assert_eq!(second["items"][0]["domain"], "b.example");
}

#[sqlx::test]
async fn bad_parameters_are_rejected(pool: PgPool) {
    for path in ["countries", "asns", "domains"] {
        for query in [
            "page=0",
            "from=2026-12-02T00:00:00Z&to=2026-12-01T00:00:00Z",
        ] {
            let path = format!("/api/v1/destinations/{path}?{query}");
            let (status, _) = common::get(&pool, &path).await;
            assert_eq!(status, StatusCode::BAD_REQUEST, "{path}");
        }
    }
}
