//! Avisos en directo, desde el fichero hasta el navegador.

mod common;

use std::fs::{self, OpenOptions};
use std::io::Write;
use std::path::Path;
use std::time::Duration;

use axum::Router;
use axum::body::{Body, BodyDataStream};
use axum::http::{Request, StatusCode, header};
use common::{COOKIE, send};
use futures_util::StreamExt;
use nids_backend::events::AlertEvents;
use nids_backend::{api, ingest};
use serde_json::{Value, json};
use sqlx::PgPool;
use tempfile::TempDir;
use tower::ServiceExt;

const DDOS: &str = "a97fee94-c0d7-42df-83ea-f6754fe0f36e";

fn example(file: &str) -> Vec<String> {
    let dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("../contract/v1/examples");
    let text = fs::read_to_string(dir.join(file)).unwrap();
    text.lines().map(|line| format!("{line}\n")).collect()
}

async fn open_stream(app: &Router) -> BodyDataStream {
    let request = Request::get("/api/v1/stream")
        .header(header::COOKIE, COOKIE)
        .body(Body::empty())
        .unwrap();
    let response = app.clone().oneshot(request).await.unwrap();
    assert_eq!(response.status(), StatusCode::OK);
    assert_eq!(
        response.headers()[header::CONTENT_TYPE],
        "text/event-stream"
    );
    response.into_body().into_data_stream()
}

/// El siguiente aviso: su nombre y su contenido.
async fn next_event(stream: &mut BodyDataStream) -> (String, Value) {
    let chunk = tokio::time::timeout(Duration::from_secs(8), stream.next())
        .await
        .expect("no llegó ningún aviso")
        .expect("el canal se cerró")
        .unwrap();
    let text = String::from_utf8(chunk.to_vec()).unwrap();
    let field = |name: &str| {
        let line = text.lines().find_map(|line| line.strip_prefix(name));
        line.unwrap_or_else(|| panic!("falta {name} en {text}"))
            .trim()
            .to_owned()
    };
    let data = serde_json::from_str(&field("data:")).unwrap();
    (field("event:"), data)
}

async fn wait_for_alerts(pool: &PgPool, expected: i64) {
    for _ in 0..80 {
        let count: i64 = sqlx::query_scalar("SELECT count(*) FROM alert")
            .fetch_one(pool)
            .await
            .unwrap();
        if count == expected {
            return;
        }
        tokio::time::sleep(Duration::from_millis(100)).await;
    }
    panic!("no se llegó a {expected} alertas");
}

#[sqlx::test]
async fn only_alerts_after_the_backlog_are_announced(pool: PgPool) {
    common::sign_in(&pool).await;
    let dir = TempDir::new().unwrap();
    let alerts = example("alerts.jsonl");
    fs::write(dir.path().join("alerts.jsonl"), &alerts[0]).unwrap();
    let events = AlertEvents::default();
    let app = api::router(
        pool.clone(),
        events.clone(),
        common::lan(),
        Default::default(),
    );
    let mut stream = open_stream(&app).await;

    ingest::spawn_all(&pool, dir.path(), common::lan(), &events);
    wait_for_alerts(&pool, 1).await;
    // Que termine la vuelta en la que ha leído lo atrasado.
    tokio::time::sleep(Duration::from_millis(300)).await;
    // La alerta llega antes que sus flujos, que es el peor orden.
    let mut file = OpenOptions::new()
        .append(true)
        .open(dir.path().join("alerts.jsonl"))
        .unwrap();
    file.write_all(alerts[1].as_bytes()).unwrap();
    wait_for_alerts(&pool, 2).await;
    let flows = example("alerts.flows.jsonl").concat();
    fs::write(dir.path().join("alerts.flows.jsonl"), flows).unwrap();

    let (name, alert) = next_event(&mut stream).await;
    assert_eq!(name, "alert.created");
    assert_eq!(alert["alert_id"], DDOS, "la atrasada no se anuncia");
    // Trae lo mismo que la lista, atacantes incluidos.
    assert_eq!(alert["attackers"]["ips"].as_array().unwrap().len(), 3);
    let list = send(&app, "GET", "/api/v1/alerts?label=DDoS", Some(COOKIE), None).await;
    assert_eq!(list.body["items"][0], alert);
}

#[sqlx::test]
async fn changes_reach_every_open_panel(pool: PgPool) {
    common::sign_in(&pool).await;
    let dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("../contract/v1/examples");
    let alerts = ingest::Ingestor::<ingest::Alerts>::new(pool.clone(), &dir, common::lan());
    alerts.ingest_new().await.unwrap();
    let app = api::router(
        pool.clone(),
        AlertEvents::default(),
        common::lan(),
        Default::default(),
    );
    let (mut first, mut second) = (open_stream(&app).await, open_stream(&app).await);

    let path = format!("/api/v1/alerts/{DDOS}");
    let body = Some(json!({"status": "revisada"}));
    send(&app, "PATCH", &path, Some(COOKIE), body).await;

    for stream in [&mut first, &mut second] {
        let (name, alert) = next_event(stream).await;
        assert_eq!(name, "alert.updated");
        assert_eq!(alert["alert_id"], DDOS);
        assert_eq!(alert["status"], "revisada");
    }
}
