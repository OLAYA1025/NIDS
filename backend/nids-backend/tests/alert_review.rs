//! Revisión de alertas de punta a punta: cambio de estado con historial,
//! notas y avisos en tiempo real.

mod common;

use axum::http::StatusCode;
use nids_application::alerts::AlertNotice;
use serde_json::json;
use sqlx::PgPool;

use common::{TestApp, examples_dir};

/// Primera alerta de los ejemplos del contrato.
fn first_alert_id() -> String {
    common::example_lines("alerts.jsonl")
        .first()
        .and_then(|a| a["alert_id"].as_str().map(str::to_owned))
        .unwrap_or_default()
}

#[sqlx::test(migrator = "nids_adapter_postgres::MIGRATOR")]
#[ignore = "necesita PostgreSQL (docker compose up -d)"]
async fn status_change_is_saved_with_its_history(pool: PgPool) {
    let app = TestApp::with_examples(pool).await;
    let id = first_alert_id();
    let uri = format!("/api/v1/alerts/{id}");

    let (status, body) = app
        .send_json(
            "PATCH",
            &uri,
            json!({"status": "revisada", "note": "visto"}),
        )
        .await;
    assert_eq!(status, StatusCode::OK, "{body}");
    assert_eq!(body["status"], "revisada");

    // El detalle y el filtro por estado ven el cambio.
    let (_, detail) = app.get(&uri).await;
    assert_eq!(detail["status"], "revisada");

    let (status, note) = app
        .send_json(
            "POST",
            &format!("{uri}/notes"),
            json!({"note": "segunda nota"}),
        )
        .await;
    assert_eq!(status, StatusCode::CREATED, "{note}");

    let (status, events) = app.get(&format!("{uri}/events")).await;
    assert_eq!(status, StatusCode::OK);
    let events = events.as_array().cloned().unwrap_or_default();
    assert_eq!(events.len(), 2);
    assert_eq!(events[0]["kind"], "estado");
    assert_eq!(events[0]["status"], "revisada");
    assert_eq!(events[0]["note"], "visto");
    assert_eq!(events[0]["username"], "admin");
    assert_eq!(events[1]["kind"], "nota");
    assert_eq!(events[1]["note"], "segunda nota");
    // La nota no cambia el estado.
    assert_eq!(app.get(&uri).await.1["status"], "revisada");
}

#[sqlx::test(migrator = "nids_adapter_postgres::MIGRATOR")]
#[ignore = "necesita PostgreSQL (docker compose up -d)"]
async fn unknown_alert_is_404_and_writes_nothing(pool: PgPool) {
    let app = TestApp::with_examples(pool.clone()).await;
    let uri = "/api/v1/alerts/00000000-0000-0000-0000-000000000000";
    assert_eq!(
        app.send_json("PATCH", uri, json!({"status": "revisada"}))
            .await
            .0,
        StatusCode::NOT_FOUND
    );
    assert_eq!(
        app.send_json("POST", &format!("{uri}/notes"), json!({"note": "x"}))
            .await
            .0,
        StatusCode::NOT_FOUND
    );
    let count: i64 = sqlx::query_scalar("SELECT count(*) FROM alert_event")
        .fetch_one(&pool)
        .await
        .unwrap_or(-1);
    assert_eq!(count, 0);
}

#[sqlx::test(migrator = "nids_adapter_postgres::MIGRATOR")]
#[ignore = "necesita PostgreSQL (docker compose up -d)"]
async fn history_cannot_be_edited_or_deleted(pool: PgPool) {
    let app = TestApp::with_examples(pool.clone()).await;
    let uri = format!("/api/v1/alerts/{}/notes", first_alert_id());
    app.send_json("POST", &uri, json!({"note": "permanente"}))
        .await;
    let update = sqlx::query("UPDATE alert_event SET note = 'cambiada'")
        .execute(&pool)
        .await;
    assert!(update.is_err(), "el historial no se edita");
    let delete = sqlx::query("DELETE FROM alert_event").execute(&pool).await;
    assert!(delete.is_err(), "el historial no se borra");
}

#[sqlx::test(migrator = "nids_adapter_postgres::MIGRATOR")]
#[ignore = "necesita PostgreSQL (docker compose up -d)"]
async fn ingestion_announces_new_alerts_once(pool: PgPool) {
    let app = TestApp::new(pool).await;
    let mut receiver = app.components.stream.subscribe();
    app.ingest(&examples_dir()).await;

    let mut created = 0;
    while let Ok(notice) = receiver.try_recv() {
        if matches!(notice, AlertNotice::Created(_)) {
            created += 1;
        }
    }
    assert_eq!(created, common::example_lines("alerts.jsonl").len());

    // Una segunda pasada no encuentra nada nuevo y no avisa de nuevo.
    app.ingest(&examples_dir()).await;
    assert!(receiver.try_recv().is_err());
}

#[sqlx::test(migrator = "nids_adapter_postgres::MIGRATOR")]
#[ignore = "necesita PostgreSQL (docker compose up -d)"]
async fn status_change_is_announced(pool: PgPool) {
    let app = TestApp::with_examples(pool).await;
    let mut receiver = app.components.stream.subscribe();
    let id = first_alert_id();
    app.send_json(
        "PATCH",
        &format!("/api/v1/alerts/{id}"),
        json!({"status": "falsa_alarma"}),
    )
    .await;
    match receiver.try_recv() {
        Ok(AlertNotice::Updated(r)) => {
            assert_eq!(r.alert.alert_id.to_string(), id);
            assert_eq!(r.status.as_str(), "falsa_alarma");
        }
        other => panic!("se esperaba alert.updated: {other:?}"),
    }
}
