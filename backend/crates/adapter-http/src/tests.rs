//! Tests del adaptador HTTP con casos de uso alimentados por fakes en
//! memoria: comprueban códigos, formato JSON y errores, sin base de datos.

use std::sync::Arc;

use async_trait::async_trait;
use axum::body::Body;
use axum::http::{Request, StatusCode};
use chrono::{DateTime, TimeZone, Utc};
use http_body_util::BodyExt;
use nids_application::PortError;
use nids_application::alerts::{AlertReader, AlertService};
use nids_application::health::HealthQuery;
use nids_application::ports::Clock;
use nids_domain::alert::{AlertFilter, AlertRecord, AlertStatus};
use nids_domain::contract::{Alert, AlertRole, AttackLabel, FlowAlert};
use nids_domain::health::{FileHealth, HealthReport, ServiceStatus};
use nids_domain::query::{Page, PageRequest};
use serde_json::{Value, json};
use tower::ServiceExt;
use uuid::Uuid;

use crate::{AppState, router};

fn t0() -> DateTime<Utc> {
    Utc.with_ymd_and_hms(2026, 12, 10, 12, 0, 0)
        .single()
        .unwrap_or_default()
}

struct FixedClock;
impl Clock for FixedClock {
    fn now(&self) -> DateTime<Utc> {
        t0()
    }
}

/// Caso de uso falso: devuelve siempre el mismo informe.
struct FixedHealth(HealthReport);

#[async_trait]
impl HealthQuery for FixedHealth {
    async fn check(&self) -> HealthReport {
        self.0.clone()
    }
}

const ALERT_ID: &str = "d8ae93fb-d978-473a-9563-d56dc887417c";

fn sample_alert() -> AlertRecord {
    AlertRecord {
        alert: Alert {
            alert_id: Uuid::parse_str(ALERT_ID).unwrap_or_default(),
            ts: t0(),
            label: AttackLabel::PortScan,
            role: AlertRole::Origen,
            ip: [192, 168, 50, 200].into(),
            target: None,
            flows: 20,
            confidence: 0.98,
            first_ts: t0(),
            last_ts: t0(),
            dst_ports: vec![22, 80],
            peers: 1,
            flow_ids: vec![Uuid::nil()],
        },
        status: AlertStatus::Nueva,
    }
}

/// Lector falso: una sola alerta guardada. Recuerda el último filtro.
#[derive(Default)]
struct OneAlert {
    last_filter: std::sync::Mutex<Option<AlertFilter>>,
}

#[async_trait]
impl AlertReader for OneAlert {
    async fn list(&self, f: &AlertFilter, p: PageRequest) -> Result<Page<AlertRecord>, PortError> {
        if let Ok(mut last) = self.last_filter.lock() {
            *last = Some(f.clone());
        }
        Ok(Page {
            items: vec![sample_alert()],
            page: p.page,
            page_size: p.page_size,
            total: 1,
        })
    }
    async fn get(&self, id: Uuid) -> Result<Option<AlertRecord>, PortError> {
        Ok((id.to_string() == ALERT_ID).then(sample_alert))
    }
    async fn flows(&self, _: Uuid, p: PageRequest) -> Result<Page<FlowAlert>, PortError> {
        Ok(Page {
            items: vec![],
            page: p.page,
            page_size: p.page_size,
            total: 0,
        })
    }
}

fn report(database_ok: bool) -> HealthReport {
    HealthReport {
        status: if database_ok {
            ServiceStatus::Ok
        } else {
            ServiceStatus::Degraded
        },
        database_ok,
        data_flowing: database_ok,
        files: vec![FileHealth {
            file: "alerts.jsonl".into(),
            last_line_at: Some(t0()),
            stale: false,
        }],
    }
}

fn app_with(health: HealthReport, reader: Arc<OneAlert>) -> axum::Router {
    router(AppState {
        health: Arc::new(FixedHealth(health)),
        alerts: Arc::new(AlertService::new(reader, Arc::new(FixedClock))),
    })
}

/// Hace una petición al router sin abrir ningún puerto de red.
async fn get_json(app: axum::Router, uri: &str) -> (StatusCode, Value) {
    let request = Request::get(uri).body(Body::empty()).unwrap_or_default();
    // `oneshot` envía una sola petición al router, como si llegara por red.
    let response = match app.oneshot(request).await {
        Ok(r) => r,
        Err(never) => match never {},
    };
    let status = response.status();
    let bytes = response
        .into_body()
        .collect()
        .await
        .map(|b| b.to_bytes())
        .unwrap_or_default();
    let body = serde_json::from_slice(&bytes).unwrap_or(Value::Null);
    (status, body)
}

async fn get(uri: &str) -> (StatusCode, Value) {
    get_json(app_with(report(true), Arc::default()), uri).await
}

#[tokio::test]
async fn health_ok_returns_200_and_contract_time_format() {
    let (status, body) = get("/api/v1/health").await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(
        body,
        json!({
            "status": "ok",
            "database": "ok",
            "data_flowing": true,
            "files": [{"file": "alerts.jsonl", "last_line_at": "2026-12-10T12:00:00.000Z", "stale": false}]
        })
    );
}

#[tokio::test]
async fn health_with_database_down_returns_503() {
    let (status, body) = get_json(app_with(report(false), Arc::default()), "/api/v1/health").await;
    assert_eq!(status, StatusCode::SERVICE_UNAVAILABLE);
    assert_eq!(body["status"], "degradado");
    assert_eq!(body["database"], "error");
}

#[tokio::test]
async fn unknown_route_is_404() {
    let (status, _) = get("/api/v1/nope").await;
    assert_eq!(status, StatusCode::NOT_FOUND);
}

#[tokio::test]
async fn alert_list_is_a_page_of_alerts() {
    let (status, body) = get("/api/v1/alerts?page_size=10").await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(body["total"], 1);
    assert_eq!(body["page"], 1);
    assert_eq!(body["page_size"], 10);
    let a = &body["items"][0];
    assert_eq!(a["alert_id"], ALERT_ID);
    assert_eq!(a["label"], "PortScan");
    assert_eq!(a["role"], "origen");
    assert_eq!(a["ip"], "192.168.50.200");
    assert_eq!(a["status"], "nueva");
    assert_eq!(a["ts"], "2026-12-10T12:00:00.000Z");
    assert!(a.get("flow_ids").is_none(), "la lista no lleva flow_ids");
}

#[tokio::test]
async fn alert_filters_reach_the_use_case() {
    let reader = Arc::new(OneAlert::default());
    let uri = "/api/v1/alerts?status=falsa_alarma&label=DDoS&ip=10.0.0.1\
               &from=2026-12-01T00:00:00.000Z&to=2026-12-02T00:00:00.000Z";
    let (status, _) = get_json(app_with(report(true), reader.clone()), uri).await;
    assert_eq!(status, StatusCode::OK);
    let f = reader.last_filter.lock().ok().and_then(|f| f.clone());
    let f = f.unwrap_or_else(|| panic!("no llegó ningún filtro"));
    assert_eq!(f.status, Some(AlertStatus::FalsaAlarma));
    assert_eq!(f.label, Some(AttackLabel::DDoS));
    assert_eq!(f.ip.map(|ip| ip.to_string()), Some("10.0.0.1".into()));
    assert_eq!(f.range.to - f.range.from, chrono::TimeDelta::days(1));
}

#[tokio::test]
async fn bad_parameters_are_a_json_400() {
    for uri in [
        "/api/v1/alerts?status=inventado",
        "/api/v1/alerts?ip=no-es-ip",
        "/api/v1/alerts?page=0",
        "/api/v1/alerts?from=2026-12-02T00:00:00.000Z&to=2026-12-01T00:00:00.000Z",
        "/api/v1/alerts/no-es-uuid",
    ] {
        let (status, body) = get(uri).await;
        assert_eq!(status, StatusCode::BAD_REQUEST, "{uri}");
        assert!(body["error"].is_string(), "{uri}: {body}");
    }
}

#[tokio::test]
async fn alert_detail_includes_flow_ids() {
    let (status, body) = get(&format!("/api/v1/alerts/{ALERT_ID}")).await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(body["alert_id"], ALERT_ID);
    assert_eq!(body["flow_ids"][0], Uuid::nil().to_string());
}

#[tokio::test]
async fn unknown_alert_is_404_also_for_its_flows() {
    let other = Uuid::nil();
    let (status, body) = get(&format!("/api/v1/alerts/{other}")).await;
    assert_eq!(status, StatusCode::NOT_FOUND);
    assert_eq!(body["error"], "alerta no encontrada");
    let (status, _) = get(&format!("/api/v1/alerts/{other}/flows")).await;
    assert_eq!(status, StatusCode::NOT_FOUND);
}

#[tokio::test]
async fn openapi_document_lists_the_routes() {
    let (status, body) = get("/api/openapi.json").await;
    assert_eq!(status, StatusCode::OK);
    for path in [
        "/api/v1/health",
        "/api/v1/alerts",
        "/api/v1/alerts/{id}/flows",
    ] {
        assert!(body["paths"].get(path).is_some(), "falta {path}");
    }
}
