//! El tráfico, desde el fichero hasta las cifras del panel.

mod common;

use std::fs;
use std::path::Path;
use std::sync::LazyLock;

use axum::http::StatusCode;
use chrono::{DateTime, DurationRound, SecondsFormat, TimeDelta, Utc};
use nids_backend::ingest::{Alerts, Ingested, Ingestor, Traffic};
use serde_json::{Value, json};
use sqlx::PgPool;
use tempfile::TempDir;

const ROUTER: &str = "192.168.50.1";
const PHONE: &str = "192.168.50.20";
const LAPTOP: &str = "192.168.50.30";
const WEB: &str = "203.0.113.10";

fn iso(ts: DateTime<Utc>) -> String {
    ts.to_rfc3339_opts(SecondsFormat::Millis, true)
}

/// Una hora en punto reciente: los datos viejos no se cargan.
fn base() -> DateTime<Utc> {
    // Una sola vez, por si el test cruza una hora en punto.
    static BASE: LazyLock<DateTime<Utc>> = LazyLock::new(|| {
        let this_hour = Utc::now().duration_trunc(TimeDelta::hours(1)).unwrap();
        this_hour - TimeDelta::hours(3)
    });
    *BASE
}

/// Un flujo de `src` a `dst`, con los segundos contados desde `base`.
fn flow(src: &str, dst: &str, seconds: (i64, i64), bytes: (i64, i64)) -> Value {
    let at = |seconds| iso(base() + TimeDelta::seconds(seconds));
    json!({
        "flow_id": uuid::Uuid::from_u128(rand_id()),
        "first_ts": at(seconds.0), "last_ts": at(seconds.1),
        "src_ip": src, "src_port": 40000, "src_mac": "02:00:00:00:00:20",
        "dst_ip": dst, "dst_port": 443, "dst_mac": "02:00:00:00:00:01",
        "protocol": 6, "ip_version": if src.contains(':') { 6 } else { 4 },
        "src2dst_bytes": bytes.0, "dst2src_bytes": bytes.1,
        "src2dst_packets": 3, "dst2src_packets": 6,
        "in_scope": true, "expiration": "inactividad"
    })
}

/// Un id distinto en cada llamada, con forma de UUID v4.
fn rand_id() -> u128 {
    use std::sync::atomic::{AtomicU64, Ordering};
    static NEXT: AtomicU64 = AtomicU64::new(1);
    0x4000_8000_0000_0000_0000 | u128::from(NEXT.fetch_add(1, Ordering::Relaxed))
}

async fn ingest(pool: &PgPool, flows: &[Value]) -> Ingested {
    let dir = TempDir::new().unwrap();
    let text: String = flows.iter().map(|flow| format!("{flow}\n")).collect();
    fs::write(dir.path().join("traffic.flows.jsonl"), text).unwrap();
    let traffic = Ingestor::<Traffic>::new(pool.clone(), dir.path());
    traffic.ingest_new().await.unwrap()
}

/// `query` sobre los `minutes` siguientes a `base`.
async fn ask(pool: &PgPool, path: &str, minutes: i64, query: &str) -> Value {
    let (from, to) = (base(), base() + TimeDelta::minutes(minutes));
    let path = format!("/api/v1{path}?from={}&to={}{query}", iso(from), iso(to));
    let (status, body) = common::get(pool, &path).await;
    assert_eq!(status, StatusCode::OK, "{body}");
    body
}

/// La subida y la bajada de cada intervalo.
fn bytes(series: &Value) -> Vec<(i64, i64)> {
    let get = |item: &Value, key: &str| item[key].as_i64().unwrap();
    let items = series["items"].as_array().unwrap().iter();
    items
        .map(|item| (get(item, "up_bytes"), get(item, "down_bytes")))
        .collect()
}

#[sqlx::test]
async fn a_flow_is_shared_out_among_its_minutes(pool: PgPool) {
    // El ejemplo de la guía: 30 s en el primer minuto y 60 s en el segundo.
    ingest(&pool, &[flow(PHONE, WEB, (30, 120), (900, 9000))]).await;

    let series = ask(&pool, "/traffic/series", 4, "&step=minute").await;

    assert_eq!(bytes(&series), [(300, 3000), (600, 6000), (0, 0), (0, 0)]);
    assert_eq!(series["step"], "minute");
    let first = &series["items"][0];
    assert_eq!(first["ts"], iso(base()));
    assert_eq!(
        (&first["up_packets"], &first["down_packets"]),
        (&json!(1), &json!(2))
    );
    let hours = ask(&pool, "/traffic/series", 120, "&step=hour").await;
    assert_eq!(bytes(&hours), [(900, 9000), (0, 0)]);
}

#[sqlx::test]
async fn reading_the_same_flows_twice_adds_nothing(pool: PgPool) {
    let repeated = flow(PHONE, WEB, (0, 10), (100, 200));
    let flows = [repeated.clone(), repeated, flow(PHONE, WEB, (5, 6), (1, 2))];

    ingest(&pool, &flows).await;
    ingest(&pool, &flows).await;

    let series = ask(&pool, "/traffic/series", 1, "&step=minute").await;
    assert_eq!(bytes(&series), [(101, 202)]);
}

#[sqlx::test]
async fn flows_older_than_a_week_are_skipped(pool: PgPool) {
    let mut old = flow(PHONE, WEB, (0, 10), (100, 200));
    for key in ["first_ts", "last_ts"] {
        old[key] = iso(Utc::now() - TimeDelta::hours(7 * 24 + 1)).into();
    }
    let mut recent = old.clone();
    recent["flow_id"] = "00000000-0000-4000-8000-00000000ffff".into();
    for key in ["first_ts", "last_ts"] {
        recent[key] = iso(Utc::now() - TimeDelta::hours(7 * 24 - 1)).into();
    }

    let ingested = ingest(&pool, &[old, recent]).await;

    assert_eq!((ingested.lines, ingested.expired), (2, 1));
    let stored: i64 = sqlx::query_scalar("SELECT count(*) FROM traffic_flow")
        .fetch_one(&pool)
        .await
        .unwrap();
    assert_eq!(stored, 1);
}

#[sqlx::test]
async fn every_field_of_a_flow_is_stored(pool: PgPool) {
    let original = flow(PHONE, WEB, (30, 120), (900, 9000));
    ingest(&pool, std::slice::from_ref(&original)).await;

    let stored: Value = sqlx::query_scalar("SELECT to_jsonb(t) FROM traffic_flow t")
        .fetch_one(&pool)
        .await
        .unwrap();

    for (key, value) in original.as_object().unwrap() {
        if key.ends_with("_ts") {
            let parse = |text: &Value| text.as_str().unwrap().parse::<DateTime<Utc>>().unwrap();
            assert_eq!(parse(&stored[key]), parse(value), "{key}");
        } else {
            assert_eq!(&stored[key], value, "{key}");
        }
    }
}

#[sqlx::test]
async fn upload_is_what_leaves_the_network(pool: PgPool) {
    let mut multicast = flow(PHONE, "224.0.0.251", (0, 1), (5000, 0));
    multicast["in_scope"] = false.into();
    ingest(
        &pool,
        &[
            flow(PHONE, WEB, (0, 1), (10, 100)),
            // Alguien de fuera inicia: lo que envía entra en la red.
            flow(WEB, LAPTOP, (0, 1), (1000, 1)),
            // Entre equipos de la red sube lo que envía quien inicia.
            flow(PHONE, LAPTOP, (0, 1), (7, 3)),
            multicast,
        ],
    )
    .await;

    let series = ask(&pool, "/traffic/series", 1, "&step=minute").await;
    assert_eq!(bytes(&series), [(10 + 1 + 7, 100 + 1000 + 3)]);

    let hosts = ask(&pool, "/traffic/top-hosts", 1, "").await;
    let summary: Vec<_> = hosts["items"].as_array().unwrap().iter().collect();
    assert_eq!(hosts["total"], 2, "ni Internet ni multicast son hosts");
    // Cada uno ve su propia subida y bajada.
    let host = |ip, up: i64, down: i64, up_packets: i64, down_packets: i64| {
        json!({
            "ip": ip, "up_bytes": up, "down_bytes": down, "total_bytes": up + down,
            "up_packets": up_packets, "down_packets": down_packets
        })
    };
    assert_eq!(*summary[0], host(LAPTOP, 1 + 3, 1000 + 7, 12, 6));
    assert_eq!(*summary[1], host(PHONE, 10 + 7, 100 + 3, 6, 12));
}

#[sqlx::test]
async fn conversations_are_ranked_by_bytes(pool: PgPool) {
    ingest(
        &pool,
        &[
            flow(PHONE, WEB, (0, 90), (10, 100)),
            flow(PHONE, WEB, (100, 110), (1, 2)),
            flow(LAPTOP, WEB, (0, 1), (500, 500)),
            flow(LAPTOP, ROUTER, (0, 0), (1, 1)),
        ],
    )
    .await;

    let top = ask(&pool, "/traffic/top-conversations", 5, "&page_size=2").await;

    assert_eq!(top["total"], 3);
    assert_eq!(top["items"].as_array().unwrap().len(), 2);
    assert_eq!(top["items"][0]["src_ip"], LAPTOP);
    assert_eq!(
        top["items"][1],
        json!({
            "src_ip": PHONE, "dst_ip": WEB, "src2dst_bytes": 11, "dst2src_bytes": 102,
            "total_bytes": 113, "flows": 2, "duration_ms": 100_000
        })
    );
    let last = ask(
        &pool,
        "/traffic/top-conversations",
        5,
        "&page=2&page_size=2",
    )
    .await;
    assert_eq!(last["items"][0]["dst_ip"], ROUTER);
}

#[sqlx::test]
async fn unusual_intervals_are_marked_as_peaks(pool: PgPool) {
    // 20 minutos tranquilos y uno con una descarga grande.
    let mut flows: Vec<_> = (0..20)
        .filter(|minute| *minute != 7)
        .map(|minute| flow(PHONE, WEB, (minute * 60, minute * 60 + 1), (0, 100)))
        .collect();
    flows.push(flow(PHONE, WEB, (7 * 60, 7 * 60 + 1), (0, 5000)));
    ingest(&pool, &flows).await;

    let series = ask(&pool, "/traffic/series", 20, "&step=minute").await;

    let items = series["items"].as_array().unwrap();
    let peaks: Vec<_> = (0..20).filter(|i| items[*i]["peak"] == true).collect();
    assert_eq!(peaks, [7]);
}

#[sqlx::test]
async fn the_overview_sums_up_the_range(pool: PgPool) {
    // Una IP que no existe: recibe, pero nunca contesta.
    let mut unanswered = flow(PHONE, "192.168.50.99", (0, 1), (60, 0));
    unanswered["dst2src_packets"] = 0.into();
    ingest(
        &pool,
        &[
            flow(PHONE, WEB, (0, 1), (10, 100)),
            flow(PHONE, ROUTER, (0, 1), (1, 2)),
            unanswered,
            flow(LAPTOP, WEB, (7200, 7201), (9, 9)),
        ],
    )
    .await;
    let examples = Path::new(env!("CARGO_MANIFEST_DIR")).join("../contract/v1/examples");
    let alerts = Ingestor::<Alerts>::new(pool.clone(), &examples);
    alerts.ingest_new().await.unwrap();
    // Tres dentro del rango, una de ellas falsa alarma, y una fuera.
    sqlx::raw_sql(
        "UPDATE alert SET ts = now() - interval '30 days' WHERE label = 'DDoS';
         UPDATE alert SET ts = date_trunc('hour', now()) - interval '3 hours' WHERE label <> 'DDoS';
         UPDATE alert SET status = 'falsa_alarma' WHERE label = 'PortScan'",
    )
    .execute(&pool)
    .await
    .unwrap();

    let overview = ask(&pool, "/overview", 5, "").await;

    assert_eq!(
        overview,
        json!({
            "from": iso(base()), "to": iso(base() + TimeDelta::minutes(5)),
            // Las nuevas no dependen del rango: están sin mirar.
            "new_alerts": 3, "attacks": 2,
            "traffic": {"up_bytes": 71, "down_bytes": 102, "total_bytes": 173},
            "active_devices": 1
        })
    );
}

#[sqlx::test]
async fn without_a_range_the_last_day_is_used(pool: PgPool) {
    ingest(&pool, &[flow(PHONE, WEB, (0, 1), (10, 100))]).await;

    let (status, series) = common::get(&pool, "/api/v1/traffic/series?step=hour").await;

    assert_eq!(status, StatusCode::OK, "{series}");
    // 24 horas y la que está a medias.
    assert_eq!(bytes(&series).len(), 25);
    assert_eq!(bytes(&series).iter().map(|b| b.1).sum::<i64>(), 100);
}

#[sqlx::test]
async fn long_ranges_use_hours(pool: PgPool) {
    ingest(&pool, &[flow(PHONE, WEB, (0, 1), (10, 100))]).await;
    for (days, step) in [(7, "minute"), (30, "hour")] {
        let from = iso(Utc::now() - TimeDelta::days(days));
        let path = format!("/api/v1/traffic/series?from={from}");
        let (_, series) = common::get(&pool, &path).await;
        assert_eq!(series["step"], step);
        for path in ["top-hosts", "top-conversations"] {
            let path = format!("/api/v1/traffic/{path}?from={from}");
            let (_, top) = common::get(&pool, &path).await;
            assert_eq!(top["items"][0]["total_bytes"], 110, "{path}");
        }
    }
}

#[sqlx::test]
async fn bad_ranges_are_rejected(pool: PgPool) {
    for query in [
        "/traffic/series?step=day",
        "/traffic/series?from=2026-01-01T00:00:00Z&to=2026-12-01T00:00:00Z&step=minute",
        "/traffic/series?from=2026-12-02T00:00:00Z&to=2026-12-01T00:00:00Z",
        "/traffic/top-hosts?from=ayer",
        "/traffic/top-conversations?page_size=501",
        "/overview?from=2026-12-02T00:00:00Z&to=2026-12-01T00:00:00Z",
    ] {
        let (status, body) = common::get(&pool, &format!("/api/v1{query}")).await;
        assert_eq!(status, StatusCode::BAD_REQUEST, "{query}");
        assert_eq!(body["error"]["code"], "invalid_request");
    }
}

#[sqlx::test]
async fn ingests_the_contract_example(pool: PgPool) {
    let examples = Path::new(env!("CARGO_MANIFEST_DIR")).join("../contract/v1/examples");
    let text = fs::read_to_string(examples.join("traffic.flows.jsonl")).unwrap();
    // El mismo fichero, pero de ayer: los datos viejos no se cargan.
    let yesterday = (Utc::now() - TimeDelta::days(1)).format("%Y-%m-%d");
    let flows: Vec<Value> = text
        .replace("2026-12-03T", &format!("{yesterday}T"))
        .lines()
        .map(|line| serde_json::from_str(line).unwrap())
        .collect();
    let expected: i64 = flows
        .iter()
        .flat_map(|flow| [&flow["src2dst_bytes"], &flow["dst2src_bytes"]])
        .map(|bytes| bytes.as_i64().unwrap())
        .sum();

    assert_eq!(ingest(&pool, &flows).await.lines, 116);

    let from = format!("{yesterday}T00:00:00Z");
    let (_, overview) = common::get(&pool, &format!("/api/v1/overview?from={from}")).await;
    assert_eq!(overview["traffic"]["total_bytes"], expected);
}
