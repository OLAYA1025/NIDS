//! `/alerts/export`: las alertas ya juzgadas, para reentrenar el modelo.

mod common;

use std::path::Path;
use std::sync::Arc;

use axum::Router;
use axum::body::{Body, to_bytes};
use axum::http::{HeaderMap, Request, StatusCode, header};
use common::{COOKIE, send};
use nids_backend::api;
use nids_backend::events::AlertEvents;
use nids_backend::ingest::{Alerts, FlowAlerts, Ingestor};
use serde_json::{Value, json};
use sqlx::PgPool;

async fn app(pool: &PgPool) -> Router {
    let dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("../contract/v1/examples");
    let alerts = Ingestor::<Alerts>::new(pool.clone(), &dir, common::lan());
    alerts.ingest_new().await.unwrap();
    let flows = Ingestor::<FlowAlerts>::new(pool.clone(), &dir, common::lan());
    flows.ingest_new().await.unwrap();
    common::sign_in(pool).await;
    let events = AlertEvents::default();
    api::router(pool.clone(), events, common::lan(), Arc::default())
}

async fn export(app: &Router, query: &str) -> (HeaderMap, Vec<Value>) {
    let request = Request::get(format!("/api/v1/alerts/export{query}"))
        .header(header::COOKIE, COOKIE)
        .body(Body::empty())
        .unwrap();
    let response = tower::ServiceExt::oneshot(app.clone(), request)
        .await
        .unwrap();
    assert_eq!(response.status(), StatusCode::OK);
    let headers = response.headers().clone();
    let body = to_bytes(response.into_body(), usize::MAX).await.unwrap();
    let text = String::from_utf8(body.to_vec()).unwrap();
    assert!(text.is_empty() || text.ends_with('\n'));
    let lines = text.lines().map(|line| serde_json::from_str(line).unwrap());
    (headers, lines.collect())
}

async fn get(app: &Router, path: &str) -> Value {
    let path = format!("/api/v1{path}");
    send(app, "GET", &path, Some(COOKIE), None).await.body
}

#[sqlx::test]
async fn exports_the_alerts_that_have_been_judged(pool: PgPool) {
    let app = app(&pool).await;
    let alerts = get(&app, "/alerts").await["items"].clone();
    // De más nueva a más vieja: se juzgan la primera y la última.
    let judged = [(&alerts[3], "revisada"), (&alerts[0], "falsa_alarma")];
    for (alert, status) in judged {
        let path = format!("/api/v1/alerts/{}", alert["alert_id"].as_str().unwrap());
        let body = json!({"status": status, "note": "línea 1\nlínea 2"});
        let reply = send(&app, "PATCH", &path, Some(COOKIE), Some(body)).await;
        assert_eq!(reply.status, StatusCode::OK);
    }

    let (headers, lines) = export(&app, "").await;

    assert_eq!(headers[header::CONTENT_TYPE], "application/x-ndjson");
    let disposition = headers[header::CONTENT_DISPOSITION].to_str().unwrap();
    assert!(
        disposition.starts_with("attachment; filename="),
        "{disposition}"
    );
    assert_eq!(lines.len(), 2, "las que están sin mirar no salen");
    for (line, (alert, status)) in lines.iter().zip(judged) {
        let id = alert["alert_id"].as_str().unwrap();
        // Es el detalle de la alerta, más todos sus flujos y su historial.
        let mut expected = get(&app, &format!("/alerts/{id}")).await;
        assert_eq!(expected["status"], status);
        let flows = get(&app, &format!("/alerts/{id}/flows?page_size=500")).await;
        assert!(flows["total"].as_i64().unwrap() > 0);
        expected["related_flows"] = flows["items"].clone();
        let events = get(&app, &format!("/alerts/{id}/events")).await;
        assert_eq!(events["total"], 1);
        expected["events"] = events["items"].clone();
        assert_eq!(*line, expected);
    }
}

#[sqlx::test]
async fn the_export_can_be_limited_by_date(pool: PgPool) {
    let app = app(&pool).await;
    assert!(export(&app, "").await.1.is_empty());
    sqlx::raw_sql("UPDATE alert SET status = 'revisada'")
        .execute(&pool)
        .await
        .unwrap();
    let alerts = get(&app, "/alerts").await["items"].clone();
    let newest = alerts[0]["ts"].as_str().unwrap();

    assert_eq!(export(&app, "").await.1.len(), 4);
    let (_, from) = export(&app, &format!("?from={newest}")).await;
    assert_eq!(from.len(), 1);
    let (_, to) = export(&app, &format!("?to={newest}")).await;
    assert_eq!(to.len(), 3);

    let path = "/api/v1/alerts/export?from=2026-12-02T00:00:00Z&to=2026-12-01T00:00:00Z";
    let reply = send(&app, "GET", path, Some(COOKIE), None).await;
    assert_eq!(reply.status, StatusCode::BAD_REQUEST);
}
