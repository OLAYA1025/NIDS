//! Lo que la persona hace con una alerta: cambiar su estado y apuntar notas.

mod common;

use std::path::Path;

use axum::Router;
use axum::http::StatusCode;
use common::{COOKIE, Reply, send};
use nids_backend::api;
use nids_backend::events::{AlertChange, AlertEvents};
use nids_backend::ingest::{Alerts, Ingestor};
use serde_json::{Value, json};
use sqlx::PgPool;

const DDOS: &str = "a97fee94-c0d7-42df-83ea-f6754fe0f36e";
const MISSING: &str = "00000000-0000-4000-8000-000000000000";

async fn app(pool: &PgPool) -> (Router, AlertEvents) {
    let examples = Path::new(env!("CARGO_MANIFEST_DIR")).join("../contract/v1/examples");
    let alerts = Ingestor::<Alerts>::new(pool.clone(), &examples, common::lan());
    alerts.ingest_new().await.unwrap();
    common::sign_in(pool).await;
    let events = AlertEvents::default();
    (
        api::router(
            pool.clone(),
            events.clone(),
            common::lan(),
            Default::default(),
        ),
        events,
    )
}

async fn patch(app: &Router, id: &str, body: Value) -> Reply {
    let path = format!("/api/v1/alerts/{id}");
    send(app, "PATCH", &path, Some(COOKIE), Some(body)).await
}

async fn add_note(app: &Router, id: &str, body: Value) -> Reply {
    let path = format!("/api/v1/alerts/{id}/notes");
    send(app, "POST", &path, Some(COOKIE), Some(body)).await
}

async fn history(app: &Router, query: &str) -> Value {
    let path = format!("/api/v1/alerts/{DDOS}/events{query}");
    let reply = send(app, "GET", &path, Some(COOKIE), None).await;
    assert_eq!(reply.status, StatusCode::OK, "{}", reply.body);
    reply.body
}

/// Los eventos sin `event_id` ni `ts`, que cambian en cada prueba.
async fn events(app: &Router) -> Vec<Value> {
    let mut items = history(app, "").await["items"].as_array().unwrap().clone();
    for item in &mut items {
        let item = item.as_object_mut().unwrap();
        assert!(item.remove("event_id").unwrap().is_i64());
        assert!(item.remove("ts").unwrap().as_str().unwrap().ends_with('Z'));
    }
    items
}

#[sqlx::test]
async fn changing_the_status_leaves_a_trace(pool: PgPool) {
    let (app, changes) = app(&pool).await;
    let mut changes = changes.subscribe();
    let path = format!("/api/v1/alerts/{DDOS}");
    let before = send(&app, "GET", &path, Some(COOKIE), None).await.body;

    let body = json!({"status": "falsa_alarma", "note": "  era una copia de seguridad "});
    let reply = patch(&app, DDOS, body).await;

    assert_eq!(reply.status, StatusCode::OK, "{}", reply.body);
    // Solo cambia el estado: los datos del modelo quedan igual.
    let mut expected = before;
    expected["status"] = "falsa_alarma".into();
    assert_eq!(reply.body, expected);
    assert_eq!(
        events(&app).await,
        [json!({
            "kind": "cambio_estado",
            "username": "ana",
            "from_status": "nueva",
            "to_status": "falsa_alarma",
            "note": "era una copia de seguridad"
        })]
    );
    let change = AlertChange::Updated(DDOS.parse().unwrap());
    assert_eq!(changes.try_recv(), Ok(change));
}

#[sqlx::test]
async fn a_mistake_can_be_undone(pool: PgPool) {
    let (app, _) = app(&pool).await;

    for status in ["revisada", "nueva"] {
        let reply = patch(&app, DDOS, json!({"status": status})).await;
        assert_eq!(reply.body["status"], status);
    }

    let events = events(&app).await;
    assert_eq!(events.len(), 2);
    assert_eq!(events[1]["from_status"], "revisada");
    assert_eq!(events[1]["to_status"], "nueva");
    assert_eq!(events[1]["note"], Value::Null);
}

#[sqlx::test]
async fn repeating_the_status_only_keeps_the_note(pool: PgPool) {
    let (app, changes) = app(&pool).await;
    let mut changes = changes.subscribe();

    let reply = patch(&app, DDOS, json!({"status": "nueva"})).await;
    assert_eq!(reply.status, StatusCode::OK);
    assert!(events(&app).await.is_empty());
    assert!(changes.try_recv().is_err());

    patch(
        &app,
        DDOS,
        json!({"status": "nueva", "note": "la miro luego"}),
    )
    .await;
    assert_eq!(
        events(&app).await,
        [json!({
            "kind": "nota",
            "username": "ana",
            "from_status": null,
            "to_status": null,
            "note": "la miro luego"
        })]
    );
}

#[sqlx::test]
async fn notes_do_not_touch_the_status(pool: PgPool) {
    let (app, changes) = app(&pool).await;
    let mut changes = changes.subscribe();

    let reply = add_note(&app, DDOS, json!({"note": "preguntado a Eva"})).await;

    assert_eq!(reply.status, StatusCode::CREATED, "{}", reply.body);
    assert_eq!(reply.body["kind"], "nota");
    assert_eq!(reply.body["note"], "preguntado a Eva");
    assert_eq!(history(&app, "").await["items"][0], reply.body);
    assert!(changes.try_recv().is_ok());
    let new: i64 = sqlx::query_scalar("SELECT count(*) FROM alert WHERE status = 'nueva'")
        .fetch_one(&pool)
        .await
        .unwrap();
    assert_eq!(new, 4);
}

#[sqlx::test]
async fn the_history_is_paged_oldest_first(pool: PgPool) {
    let (app, _) = app(&pool).await;
    for note in ["uno", "dos", "tres"] {
        add_note(&app, DDOS, json!({"note": note})).await;
    }

    let page = history(&app, "?page=2&page_size=2").await;

    assert_eq!(page["total"], 3);
    assert_eq!(page["items"].as_array().unwrap().len(), 1);
    assert_eq!(page["items"][0]["note"], "tres");
    let future = history(&app, "?from=2100-01-01T00:00:00Z").await;
    assert_eq!(future["total"], 0);
}

#[sqlx::test]
async fn bad_changes_are_rejected(pool: PgPool) {
    let (app, _) = app(&pool).await;
    for body in [
        json!({}),
        json!({"status": "cerrada"}),
        json!({"status": "revisada", "note": " "}),
        json!({"status": "revisada", "note": "ñ".repeat(2001)}),
        json!({"status": "revisada", "note": "nulo \u{0} dentro"}),
        // Los datos del modelo no se tocan: mejor decirlo que callar.
        json!({"status": "revisada", "label": "DoS"}),
    ] {
        let reply = patch(&app, DDOS, body.clone()).await;
        assert_eq!(reply.status, StatusCode::BAD_REQUEST, "{body}");
        assert_eq!(reply.body["error"]["code"], "invalid_request");
    }
    for body in [
        json!({}),
        json!({"note": ""}),
        json!({"note": "ñ".repeat(2001)}),
    ] {
        let reply = add_note(&app, DDOS, body).await;
        assert_eq!(reply.status, StatusCode::BAD_REQUEST);
    }
    assert!(events(&app).await.is_empty());

    let longest = add_note(&app, DDOS, json!({"note": "ñ".repeat(2000)})).await;
    assert_eq!(longest.status, StatusCode::CREATED);
}

#[sqlx::test]
async fn unknown_alerts_are_not_found(pool: PgPool) {
    let (app, _) = app(&pool).await;
    let path = format!("/api/v1/alerts/{MISSING}/events");
    for reply in [
        patch(&app, MISSING, json!({"status": "revisada"})).await,
        add_note(&app, MISSING, json!({"note": "hola"})).await,
        send(&app, "GET", &path, Some(COOKIE), None).await,
    ] {
        assert_eq!(reply.status, StatusCode::NOT_FOUND);
        assert_eq!(reply.body["error"]["code"], "not_found");
    }
}

#[sqlx::test]
async fn the_history_cannot_be_rewritten(pool: PgPool) {
    let (app, _) = app(&pool).await;
    add_note(&app, DDOS, json!({"note": "original"})).await;

    for sql in [
        "UPDATE alert_event SET note = 'otra cosa'",
        "DELETE FROM alert_event",
        "TRUNCATE alert_event",
        "DELETE FROM alert",
    ] {
        assert!(sqlx::raw_sql(sql).execute(&pool).await.is_err(), "{sql}");
    }
    assert_eq!(events(&app).await[0]["note"], "original");
}
