mod common;

use std::path::Path;

use axum::http::StatusCode;
use nids_backend::ingest::{Alerts, FlowAlerts, Ingestor};
use serde_json::{Value, json};
use sqlx::PgPool;

// Las cuatro alertas de `contract/v1/examples/`, de la más nueva a la más vieja.
const BRUTE_FORCE: &str = "bf1c0260-4e8f-4fe2-adfc-deaf9101b706";
const DOS: &str = "142e0f98-ae99-4691-b7a3-6672413e4826";
const DDOS: &str = "a97fee94-c0d7-42df-83ea-f6754fe0f36e";
const PORT_SCAN: &str = "d8ae93fb-d978-473a-9563-d56dc887417c";

async fn load_alerts(pool: &PgPool) {
    let dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("../contract/v1/examples");
    let ingestor = Ingestor::<Alerts>::new(pool.clone(), &dir, common::lan());
    assert_eq!(ingestor.ingest_new().await.unwrap().lines, 4);
}

async fn load_flows(pool: &PgPool) {
    let dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("../contract/v1/examples");
    let ingestor = Ingestor::<FlowAlerts>::new(pool.clone(), &dir, common::lan());
    assert_eq!(ingestor.ingest_new().await.unwrap().lines, 84);
}

async fn get_ok(pool: &PgPool, path: &str) -> Value {
    let (status, body) = common::get(pool, path).await;
    assert_eq!(status, StatusCode::OK, "{path}: {body}");
    body
}

/// Los `alert_id` de una respuesta de `/alerts`, en orden.
async fn ids(pool: &PgPool, query: &str) -> Vec<String> {
    let body = get_ok(pool, &format!("/api/v1/alerts?{query}")).await;
    let ids: Vec<String> = body["items"]
        .as_array()
        .unwrap()
        .iter()
        .map(|alert| alert["alert_id"].as_str().unwrap().into())
        .collect();
    assert_eq!(body["total"], ids.len(), "{query}");
    ids
}

#[sqlx::test]
async fn lists_all_alerts_newest_first(pool: PgPool) {
    load_alerts(&pool).await;
    load_flows(&pool).await;

    let body = get_ok(&pool, "/api/v1/alerts").await;

    assert_eq!(body["page"], 1);
    assert_eq!(body["page_size"], 50);
    assert_eq!(body["total"], 4);
    assert_eq!(
        body["items"][0],
        json!({
            "alert_id": BRUTE_FORCE,
            "ts": "2026-12-03T23:39:16.008Z",
            "label": "FuerzaBruta",
            "role": "origen",
            "ip": "192.168.50.202",
            "target": "192.168.50.1",
            "flows": 10,
            "confidence": 0.9754,
            "first_ts": "2026-12-03T23:39:03.801Z",
            "last_ts": "2026-12-03T23:39:16.008Z",
            "dst_ports": [22],
            "peers": 1,
            "status": "nueva",
            "attackers": {"total": 1, "ips": ["192.168.50.202"]},
            "targets": {"total": 1, "ips": ["192.168.50.1"]}
        })
    );
    assert_eq!(ids(&pool, "").await, [BRUTE_FORCE, DOS, DDOS, PORT_SCAN]);
}

#[sqlx::test]
async fn pages_keep_the_total(pool: PgPool) {
    load_alerts(&pool).await;

    let second = get_ok(&pool, "/api/v1/alerts?page=2&page_size=3").await;
    assert_eq!(second["items"].as_array().unwrap().len(), 1);
    assert_eq!(second["items"][0]["alert_id"], PORT_SCAN);
    assert_eq!(second["total"], 4);

    let beyond = get_ok(&pool, "/api/v1/alerts?page=9&page_size=3").await;
    assert_eq!(
        beyond,
        json!({"items": [], "page": 9, "page_size": 3, "total": 4})
    );
}

#[sqlx::test]
async fn filters_by_status_label_and_time(pool: PgPool) {
    load_alerts(&pool).await;
    sqlx::query("UPDATE alert SET status = 'falsa_alarma' WHERE label = 'DoS'")
        .execute(&pool)
        .await
        .unwrap();

    assert_eq!(ids(&pool, "status=falsa_alarma").await, [DOS]);
    assert_eq!(ids(&pool, "label=DDoS").await, [DDOS]);
    assert!(ids(&pool, "label=DDoS&status=revisada").await.is_empty());
    // `from` entra en el rango y `to` no: dos rangos seguidos no repiten nada.
    let (dos, brute) = ("2026-12-03T23:36:18.686Z", "2026-12-03T23:39:16.008Z");
    assert_eq!(ids(&pool, &format!("from={dos}&to={brute}")).await, [DOS]);
    assert_eq!(ids(&pool, &format!("from={brute}")).await, [BRUTE_FORCE]);
}

#[sqlx::test]
async fn the_ip_filter_also_looks_at_the_flows(pool: PgPool) {
    load_alerts(&pool).await;
    load_flows(&pool).await;

    // Víctima de un DDoS y objetivo de una fuerza bruta: están en la alerta.
    assert_eq!(ids(&pool, "ip=192.168.50.54").await, [DDOS]);
    assert_eq!(ids(&pool, "ip=192.168.50.1").await, [BRUTE_FORCE]);
    // Uno de los atacantes del DDoS: solo sale en sus flujos.
    assert_eq!(ids(&pool, "ip=192.168.50.203").await, [DDOS]);
    assert_eq!(ids(&pool, "ip=192.168.50.202").await, [BRUTE_FORCE, DDOS]);
    // Es la IP exacta, no un trozo.
    assert!(ids(&pool, "ip=192.168.50.20").await.is_empty());
}

#[sqlx::test]
async fn names_the_attackers_and_targets(pool: PgPool) {
    load_alerts(&pool).await;
    load_flows(&pool).await;

    let ddos = get_ok(&pool, &format!("/api/v1/alerts/{DDOS}")).await;
    assert_eq!(ddos["attackers"]["total"], 3);
    let mut attackers: Vec<_> = ddos["attackers"]["ips"].as_array().unwrap().clone();
    attackers.sort_by_key(|ip| ip.to_string());
    assert_eq!(
        attackers,
        ["192.168.50.201", "192.168.50.202", "192.168.50.203"]
    );
    assert_eq!(
        ddos["targets"],
        json!({"total": 1, "ips": ["192.168.50.54"]})
    );

    let scan = get_ok(&pool, &format!("/api/v1/alerts/{PORT_SCAN}")).await;
    assert_eq!(scan["target"], Value::Null);
    assert_eq!(
        scan["targets"],
        json!({"total": 1, "ips": ["192.168.50.52"]})
    );
}

/// Los flujos pueden llegar después que la alerta: se enseña lo que ya se sabe.
#[sqlx::test]
async fn an_alert_without_its_flows_still_makes_sense(pool: PgPool) {
    load_alerts(&pool).await;

    let ddos = get_ok(&pool, &format!("/api/v1/alerts/{DDOS}")).await;
    // Cuántos son lo dice la propia alerta (`peers`); cuáles, todavía no.
    assert_eq!(ddos["attackers"], json!({"total": 3, "ips": []}));
    assert_eq!(
        ddos["targets"],
        json!({"total": 1, "ips": ["192.168.50.54"]})
    );
}

#[sqlx::test]
async fn at_most_ten_ips_are_listed(pool: PgPool) {
    load_alerts(&pool).await;
    sqlx::query(
        "INSERT INTO flow_alert SELECT gen_random_uuid(), now(), ('10.0.0.' || n)::inet, 40000,
            '192.168.50.54', 80, 6, 'DDoS', 0.9, $1::uuid FROM generate_series(1, 12) n",
    )
    .bind(DDOS)
    .execute(&pool)
    .await
    .unwrap();

    let ddos = get_ok(&pool, &format!("/api/v1/alerts/{DDOS}")).await;
    assert_eq!(ddos["attackers"]["total"], 12);
    assert_eq!(ddos["attackers"]["ips"].as_array().unwrap().len(), 10);
}

#[sqlx::test]
async fn the_detail_adds_the_flow_ids(pool: PgPool) {
    load_alerts(&pool).await;

    let alert = get_ok(&pool, &format!("/api/v1/alerts/{DDOS}")).await;

    assert_eq!(alert["alert_id"], DDOS);
    assert_eq!(alert["flow_ids"].as_array().unwrap().len(), 21);
}

#[sqlx::test]
async fn the_flows_are_the_union_without_duplicates(pool: PgPool) {
    load_alerts(&pool).await;
    load_flows(&pool).await;

    for (alert, expected) in [(PORT_SCAN, 21), (DDOS, 31), (DOS, 22), (BRUTE_FORCE, 10)] {
        let body = get_ok(&pool, &format!("/api/v1/alerts/{alert}/flows")).await;
        assert_eq!(body["total"], expected);
        assert_eq!(body["items"].as_array().unwrap().len(), expected);
    }

    let page = get_ok(
        &pool,
        &format!("/api/v1/alerts/{PORT_SCAN}/flows?page_size=1"),
    )
    .await;
    assert_eq!(
        page,
        json!({
            "items": [{
                "flow_id": "3f724926-32e4-434c-8b34-8cea9c31b930",
                "ts": "2026-12-03T23:31:00.000Z",
                "src_ip": "192.168.50.200",
                "src_port": 54996,
                "dst_ip": "192.168.50.52",
                "dst_port": 981,
                "protocol": 6,
                "label": "PortScan",
                "confidence": 0.9736
            }],
            "page": 1,
            "page_size": 1,
            "total": 21
        })
    );

    let to = "2026-12-03T23:31:00.018Z";
    let range = format!("/api/v1/alerts/{PORT_SCAN}/flows?to={to}");
    assert_eq!(get_ok(&pool, &range).await["total"], 1);
}

#[sqlx::test]
async fn wrong_requests_explain_what_is_wrong(pool: PgPool) {
    let missing = "00000000-0000-4000-8000-000000000000";
    for (path, status, code) in [
        (format!("/alerts/{missing}"), 404, "not_found"),
        (format!("/alerts/{missing}/flows"), 404, "not_found"),
        ("/no-existe".into(), 404, "not_found"),
        ("/alerts/123".into(), 400, "invalid_request"),
        ("/alerts?page=0".into(), 400, "invalid_request"),
        ("/alerts?page_size=0".into(), 400, "invalid_request"),
        ("/alerts?page_size=501".into(), 400, "invalid_request"),
        ("/alerts?page=uno".into(), 400, "invalid_request"),
        ("/alerts?status=abierta".into(), 400, "invalid_request"),
        ("/alerts?label=Benigno".into(), 400, "invalid_request"),
        ("/alerts?ip=192.168".into(), 400, "invalid_request"),
        ("/alerts?from=ayer".into(), 400, "invalid_request"),
        (
            "/alerts?from=2026-12-04T00:00:00Z&to=2026-12-03T00:00:00Z".into(),
            400,
            "invalid_request",
        ),
    ] {
        let (got, body) = common::get(&pool, &format!("/api/v1{path}")).await;
        assert_eq!(got.as_u16(), status, "{path}");
        assert_eq!(body["error"]["code"], code, "{path}");
        assert!(body["error"]["message"].is_string(), "{path}");
    }
}

#[sqlx::test]
async fn a_database_failure_does_not_leak_details(pool: PgPool) {
    sqlx::raw_sql("ALTER TABLE alert RENAME TO escondida")
        .execute(&pool)
        .await
        .unwrap();

    let (status, body) = common::get(&pool, "/api/v1/alerts").await;

    assert_eq!(status, StatusCode::INTERNAL_SERVER_ERROR);
    assert_eq!(body["error"]["code"], "internal_error");
    assert!(!body.to_string().contains("relation"), "{body}");
}

#[sqlx::test]
async fn the_openapi_document_describes_every_endpoint(pool: PgPool) {
    // Sin sesión: el frontend genera sus tipos desde aquí.
    let (_, api) = common::get_anonymous(&pool, "/api/docs/openapi.json").await;

    let paths: Vec<_> = api["paths"].as_object().unwrap().keys().collect();
    assert_eq!(
        paths,
        [
            "/api/v1/alerts",
            "/api/v1/alerts/export",
            "/api/v1/alerts/{id}",
            "/api/v1/alerts/{id}/events",
            "/api/v1/alerts/{id}/flows",
            "/api/v1/alerts/{id}/notes",
            "/api/v1/auth/login",
            "/api/v1/auth/logout",
            "/api/v1/auth/me",
            "/api/v1/destinations/asns",
            "/api/v1/destinations/countries",
            "/api/v1/destinations/domains",
            "/api/v1/devices",
            "/api/v1/devices/{mac}",
            "/api/v1/devices/{mac}/alerts",
            "/api/v1/devices/{mac}/conversations",
            "/api/v1/devices/{mac}/domains",
            "/api/v1/devices/{mac}/traffic",
            "/api/v1/health",
            "/api/v1/overview",
            "/api/v1/stream",
            "/api/v1/traffic/series",
            "/api/v1/traffic/top-conversations",
            "/api/v1/traffic/top-hosts"
        ]
    );
    // El frontend nombra sus tipos con esto: si cambia, su código deja de compilar.
    assert_eq!(
        api["paths"]["/api/v1/alerts"]["get"]["operationId"],
        "list_alerts"
    );
    // Las rutas protegidas lo dicen, y las abiertas no.
    assert!(api["paths"]["/api/v1/alerts"]["get"]["responses"]["401"].is_object());
    assert!(api["paths"]["/api/v1/alerts"]["get"]["security"].is_array());
    assert!(api["paths"]["/api/v1/health"]["get"]["security"].is_null());
    let (status, _) = common::get_anonymous(&pool, "/api/docs/").await;
    assert_eq!(status, StatusCode::OK);
}
