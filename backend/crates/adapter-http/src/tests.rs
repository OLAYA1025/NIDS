//! Tests del adaptador HTTP con casos de uso alimentados por fakes en
//! memoria: comprueban códigos, formato JSON y errores, sin base de datos.

use std::sync::Arc;

use async_trait::async_trait;
use axum::body::Body;
use axum::http::header::{CONTENT_TYPE, COOKIE, SET_COOKIE};
use axum::http::{HeaderMap, Request, StatusCode};
use chrono::{DateTime, TimeZone, Utc};
use http_body_util::BodyExt;
use nids_application::PortError;
use nids_application::alerts::{AlertNotice, AlertReader, AlertService, AlertWriter};
use nids_application::auth::{
    AccountStore, AuthService, PasswordHasher, SessionTokens, StoredUser,
};
use nids_application::health::HealthQuery;
use nids_application::network::{
    DestinationReader, DeviceReader, ExportItem, ExportReader, NetworkPorts, NetworkService,
    OverviewReader,
};
use nids_application::ports::Clock;
use nids_application::traffic::{TrafficReader, TrafficService};
use nids_domain::alert::{AlertEvent, AlertFilter, AlertRecord, AlertStatus, EventKind};
use nids_domain::auth::User;
use nids_domain::contract::{Alert, AlertRole, AttackLabel, FlowAlert};
use nids_domain::health::{FileHealth, HealthReport, ServiceStatus};
use nids_domain::network::{AsnStat, CountryStat, Device, DomainStat, Overview};
use nids_domain::query::{Page, PageRequest, TimeRange};
use nids_domain::traffic::{ConversationTraffic, HostTraffic, Step, TotalRow, Volume};
use serde_json::{Value, json};
use tower::ServiceExt;
use uuid::Uuid;

use crate::stream::AlertBroadcast;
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

/// Token de sesión que la cuenta falsa da por bueno.
const TOKEN: &str = "token-valido";
const PASSWORD: &str = "contraseña-correcta";

fn admin() -> User {
    User {
        id: 1,
        username: "admin".into(),
    }
}

/// Cuenta falsa: un usuario `admin` y una sola sesión válida (`TOKEN`).
struct FakeAccounts;

#[async_trait]
impl AccountStore for FakeAccounts {
    async fn find_user(&self, username: &str) -> Result<Option<StoredUser>, PortError> {
        Ok((username == "admin").then(|| StoredUser {
            user: admin(),
            password_hash: PASSWORD.into(),
        }))
    }
    async fn any_user(&self) -> Result<Option<User>, PortError> {
        Ok(Some(admin()))
    }
    async fn create_user(&self, _: &str, _: &str) -> Result<User, PortError> {
        Ok(admin())
    }
    async fn set_password(&self, _: i64, _: &str) -> Result<(), PortError> {
        Ok(())
    }
    async fn create_session(&self, _: &str, _: i64, _: DateTime<Utc>) -> Result<(), PortError> {
        Ok(())
    }
    async fn session_user(
        &self,
        digest: &str,
        _: DateTime<Utc>,
    ) -> Result<Option<User>, PortError> {
        Ok((digest == TOKEN).then(admin))
    }
    async fn delete_session(&self, _: &str) -> Result<(), PortError> {
        Ok(())
    }
}

/// Sin huella real: la "huella" es la propia contraseña (solo en tests).
struct PlainHasher;

#[async_trait]
impl PasswordHasher for PlainHasher {
    async fn hash(&self, p: &str) -> Result<String, PortError> {
        Ok(p.into())
    }
    async fn verify(&self, p: &str, h: &str) -> Result<bool, PortError> {
        Ok(p == h)
    }
}

/// Siempre el mismo token, y la huella es el propio token.
struct FixedTokens;

impl SessionTokens for FixedTokens {
    fn generate(&self) -> Result<String, PortError> {
        Ok(TOKEN.into())
    }
    fn digest(&self, token: &str) -> String {
        token.into()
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

fn event(
    kind: EventKind,
    status: Option<AlertStatus>,
    note: Option<&str>,
    user: &str,
) -> AlertEvent {
    AlertEvent {
        id: 1,
        alert_id: Uuid::parse_str(ALERT_ID).unwrap_or_default(),
        kind,
        status,
        note: note.map(str::to_owned),
        username: user.into(),
        at: t0(),
    }
}

/// Escritor falso: acepta cambios solo para `ALERT_ID`.
#[async_trait]
impl AlertWriter for OneAlert {
    async fn change_status(
        &self,
        id: Uuid,
        status: AlertStatus,
        note: Option<&str>,
        user: &str,
        _: DateTime<Utc>,
    ) -> Result<Option<(AlertRecord, AlertEvent)>, PortError> {
        Ok((id.to_string() == ALERT_ID).then(|| {
            let mut r = sample_alert();
            r.status = status;
            (r, event(EventKind::Estado, Some(status), note, user))
        }))
    }
    async fn add_note(
        &self,
        id: Uuid,
        note: &str,
        user: &str,
        _: DateTime<Utc>,
    ) -> Result<Option<AlertEvent>, PortError> {
        Ok((id.to_string() == ALERT_ID).then(|| event(EventKind::Nota, None, Some(note), user)))
    }
    async fn events(&self, _: Uuid) -> Result<Vec<AlertEvent>, PortError> {
        Ok(vec![event(EventKind::Nota, None, Some("hola"), "admin")])
    }
}

/// Tráfico falso: un solo minuto con 1000 bytes de subida.
struct NoTraffic;

#[async_trait]
impl TrafficReader for NoTraffic {
    async fn totals(
        &self,
        _: Step,
        from: DateTime<Utc>,
        _: DateTime<Utc>,
    ) -> Result<std::collections::BTreeMap<DateTime<Utc>, TotalRow>, PortError> {
        let mut m = std::collections::BTreeMap::new();
        m.insert(
            from,
            TotalRow {
                volume: Volume {
                    up_bytes: 1000,
                    ..Volume::default()
                },
                flows: 1,
            },
        );
        Ok(m)
    }
    async fn top_hosts(
        &self,
        _: Step,
        _: &TimeRange,
        p: PageRequest,
    ) -> Result<Page<HostTraffic>, PortError> {
        Ok(Page {
            items: vec![HostTraffic {
                ip: [192, 168, 50, 9].into(),
                mac: "02:00:00:00:00:09".into(),
                volume: Volume {
                    up_bytes: 10,
                    down_bytes: 90,
                    ..Volume::default()
                },
                flows: 2,
            }],
            page: p.page,
            page_size: p.page_size,
            total: 1,
        })
    }
    async fn top_conversations(
        &self,
        _: Step,
        _: &TimeRange,
        _: &[std::net::IpAddr],
        p: PageRequest,
    ) -> Result<Page<ConversationTraffic>, PortError> {
        Ok(Page {
            items: vec![ConversationTraffic {
                src_ip: [192, 168, 50, 9].into(),
                dst_ip: [8, 8, 8, 8].into(),
                bytes: 100,
                packets: 4,
                flows: 2,
                first_ts: t0(),
                last_ts: t0() + chrono::TimeDelta::milliseconds(1500),
            }],
            page: p.page,
            page_size: p.page_size,
            total: 1,
        })
    }
}

/// Red falsa: un único dispositivo, una alerta revisada para exportar y
/// el resto vacío.
struct EmptyNetwork;

const DEVICE_MAC: &str = "00:16:32:4a:7e:15";

fn empty<T>(p: PageRequest) -> Result<Page<T>, PortError> {
    Ok(Page::empty(p))
}

#[async_trait]
impl DestinationReader for EmptyNetwork {
    async fn countries(
        &self,
        _: Step,
        _: &TimeRange,
        p: PageRequest,
    ) -> Result<Page<CountryStat>, PortError> {
        Ok(Page {
            items: vec![CountryStat {
                country: None,
                bytes: 10,
                packets: 1,
                flows: 1,
                ips: 1,
            }],
            page: p.page,
            page_size: p.page_size,
            total: 1,
        })
    }
    async fn asns(
        &self,
        _: Step,
        _: &TimeRange,
        p: PageRequest,
    ) -> Result<Page<AsnStat>, PortError> {
        empty(p)
    }
    async fn domains(
        &self,
        _: &TimeRange,
        _: &[std::net::IpAddr],
        p: PageRequest,
    ) -> Result<Page<DomainStat>, PortError> {
        empty(p)
    }
}

#[async_trait]
impl DeviceReader for EmptyNetwork {
    async fn list(&self, p: PageRequest) -> Result<Page<Device>, PortError> {
        empty(p)
    }
    async fn get(&self, mac: &str) -> Result<Option<Device>, PortError> {
        Ok((mac == DEVICE_MAC).then(|| Device {
            mac: DEVICE_MAC.into(),
            ip: Some([192, 168, 50, 50].into()),
            hostname: Some("Galaxy-A54".into()),
            first_seen: t0(),
            last_seen: t0(),
            total_bytes: 5,
            leased: true,
        }))
    }
    async fn ips(&self, _: &str, _: &TimeRange) -> Result<Vec<std::net::IpAddr>, PortError> {
        Ok(vec![])
    }
    async fn totals(
        &self,
        _: &str,
        _: Step,
        _: DateTime<Utc>,
        _: DateTime<Utc>,
    ) -> Result<std::collections::BTreeMap<DateTime<Utc>, TotalRow>, PortError> {
        Ok(std::collections::BTreeMap::new())
    }
    async fn alerts(
        &self,
        _: &[std::net::IpAddr],
        _: &TimeRange,
        p: PageRequest,
    ) -> Result<Page<AlertRecord>, PortError> {
        empty(p)
    }
}

#[async_trait]
impl OverviewReader for EmptyNetwork {
    async fn overview(&self, _: Step, _: &TimeRange) -> Result<Overview, PortError> {
        Ok(Overview {
            new_alerts: 1,
            pending_alerts: 2,
            attacks: 3,
            attacks_by_label: vec![(AttackLabel::PortScan, 3)],
            total_bytes: 4,
            active_devices: 5,
        })
    }
}

#[async_trait]
impl ExportReader for EmptyNetwork {
    async fn reviewed(&self, _: &TimeRange, _: u32) -> Result<Vec<ExportItem>, PortError> {
        let mut record = sample_alert();
        record.status = AlertStatus::Revisada;
        Ok(vec![ExportItem {
            record,
            flows: vec![],
            events: vec![event(
                EventKind::Estado,
                Some(AlertStatus::Revisada),
                None,
                "admin",
            )],
        }])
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
    app_with_stream(health, reader, Arc::default())
}

fn app_with_stream(
    health: HealthReport,
    reader: Arc<OneAlert>,
    stream: Arc<AlertBroadcast>,
) -> axum::Router {
    router(AppState {
        health: Arc::new(FixedHealth(health)),
        alerts: Arc::new(AlertService::new(
            reader.clone(),
            reader,
            stream.clone(),
            Arc::new(FixedClock),
        )),
        traffic: Arc::new(TrafficService::new(
            Arc::new(NoTraffic),
            Arc::new(FixedClock),
        )),
        network: Arc::new(NetworkService::new(NetworkPorts {
            destinations: Arc::new(EmptyNetwork),
            devices: Arc::new(EmptyNetwork),
            traffic: Arc::new(NoTraffic),
            overview: Arc::new(EmptyNetwork),
            export: Arc::new(EmptyNetwork),
            vendors: None,
            clock: Arc::new(FixedClock),
        })),
        stream,
        auth: Arc::new(AuthService::new(
            Arc::new(FakeAccounts),
            Arc::new(PlainHasher),
            Arc::new(FixedTokens),
            Arc::new(FixedClock),
        )),
    })
}

/// Hace una petición al router sin abrir ningún puerto de red.
async fn send(app: axum::Router, request: Request<Body>) -> (StatusCode, Value, HeaderMap) {
    // `oneshot` envía una sola petición al router, como si llegara por red.
    let response = match app.oneshot(request).await {
        Ok(r) => r,
        Err(never) => match never {},
    };
    let status = response.status();
    let headers = response.headers().clone();
    let bytes = response
        .into_body()
        .collect()
        .await
        .map(|b| b.to_bytes())
        .unwrap_or_default();
    let body = serde_json::from_slice(&bytes).unwrap_or(Value::Null);
    (status, body, headers)
}

/// GET con la cookie de sesión válida.
async fn get_json(app: axum::Router, uri: &str) -> (StatusCode, Value) {
    let request = Request::get(uri)
        .header(COOKIE, format!("nids_session={TOKEN}"))
        .body(Body::empty())
        .unwrap_or_default();
    let (status, body, _) = send(app, request).await;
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

fn app() -> axum::Router {
    app_with(report(true), Arc::default())
}

#[tokio::test]
async fn protected_routes_without_session_are_401_json() {
    for uri in ["/api/v1/alerts", "/api/v1/auth/me"] {
        let request = Request::get(uri).body(Body::empty()).unwrap_or_default();
        let (status, body, _) = send(app(), request).await;
        assert_eq!(status, StatusCode::UNAUTHORIZED, "{uri}");
        assert_eq!(body["error"], "hace falta iniciar sesión");
    }
    // Con una cookie que no corresponde a ninguna sesión, tampoco.
    let request = Request::get("/api/v1/alerts")
        .header(COOKIE, "nids_session=inventado")
        .body(Body::empty())
        .unwrap_or_default();
    assert_eq!(send(app(), request).await.0, StatusCode::UNAUTHORIZED);
}

#[tokio::test]
async fn health_and_docs_do_not_need_a_session() {
    for uri in ["/api/v1/health", "/api/openapi.json", "/api/docs"] {
        let request = Request::get(uri).body(Body::empty()).unwrap_or_default();
        assert_eq!(send(app(), request).await.0, StatusCode::OK, "{uri}");
    }
}

fn login_request(password: &str) -> Request<Body> {
    let body = json!({"username": "admin", "password": password}).to_string();
    Request::post("/api/v1/auth/login")
        .header(CONTENT_TYPE, "application/json")
        .body(Body::from(body))
        .unwrap_or_default()
}

#[tokio::test]
async fn login_sets_a_strict_http_only_cookie() {
    let (status, body, headers) = send(app(), login_request(PASSWORD)).await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(body["username"], "admin");
    let cookie = headers
        .get(SET_COOKIE)
        .and_then(|v| v.to_str().ok())
        .unwrap_or_default();
    assert!(
        cookie.starts_with(&format!("nids_session={TOKEN};")),
        "{cookie}"
    );
    assert!(cookie.contains("HttpOnly") && cookie.contains("SameSite=Strict"));
}

#[tokio::test]
async fn wrong_password_is_401_without_cookie() {
    let (status, body, headers) = send(app(), login_request("mala")).await;
    assert_eq!(status, StatusCode::UNAUTHORIZED);
    assert_eq!(body["error"], "usuario o contraseña incorrectos");
    assert!(headers.get(SET_COOKIE).is_none());
}

#[tokio::test]
async fn me_returns_the_session_user() {
    let (status, body) = get_json(app(), "/api/v1/auth/me").await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(body["username"], "admin");
}

#[tokio::test]
async fn logout_clears_the_cookie() {
    let request = Request::post("/api/v1/auth/logout")
        .header(COOKIE, format!("nids_session={TOKEN}"))
        .body(Body::empty())
        .unwrap_or_default();
    let (status, _, headers) = send(app(), request).await;
    assert_eq!(status, StatusCode::NO_CONTENT);
    let cookie = headers
        .get(SET_COOKIE)
        .and_then(|v| v.to_str().ok())
        .unwrap_or_default();
    assert!(cookie.contains("Max-Age=0"), "{cookie}");
}

fn json_request(method: &str, uri: &str, body: Value) -> Request<Body> {
    Request::builder()
        .method(method)
        .uri(uri)
        .header(COOKIE, format!("nids_session={TOKEN}"))
        .header(CONTENT_TYPE, "application/json")
        .body(Body::from(body.to_string()))
        .unwrap_or_default()
}

#[tokio::test]
async fn patch_changes_status_and_notifies_the_stream() {
    let stream = Arc::new(AlertBroadcast::default());
    let mut receiver = stream.subscribe();
    let app = app_with_stream(report(true), Arc::default(), stream);
    let uri = format!("/api/v1/alerts/{ALERT_ID}");
    let (status, body, _) = send(
        app,
        json_request(
            "PATCH",
            &uri,
            json!({"status": "falsa_alarma", "note": "era el NAS"}),
        ),
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(body["status"], "falsa_alarma");
    match receiver.try_recv() {
        Ok(AlertNotice::Updated(r)) => assert_eq!(r.status, AlertStatus::FalsaAlarma),
        other => panic!("se esperaba alert.updated: {other:?}"),
    }
}

#[tokio::test]
async fn patch_rejects_unknown_status_and_unknown_alert() {
    let uri = format!("/api/v1/alerts/{ALERT_ID}");
    let (status, body, _) = send(
        app(),
        json_request("PATCH", &uri, json!({"status": "borrada"})),
    )
    .await;
    assert_eq!(status, StatusCode::BAD_REQUEST);
    assert!(body["error"].is_string());
    let other = format!("/api/v1/alerts/{}", Uuid::nil());
    let (status, _, _) = send(
        app(),
        json_request("PATCH", &other, json!({"status": "revisada"})),
    )
    .await;
    assert_eq!(status, StatusCode::NOT_FOUND);
}

#[tokio::test]
async fn notes_are_created_with_the_session_user() {
    let uri = format!("/api/v1/alerts/{ALERT_ID}/notes");
    let (status, body, _) = send(
        app(),
        json_request("POST", &uri, json!({"note": "  revisar  "})),
    )
    .await;
    assert_eq!(status, StatusCode::CREATED);
    assert_eq!(body["kind"], "nota");
    assert_eq!(body["note"], "revisar");
    assert_eq!(body["username"], "admin");
    let (status, _, _) = send(app(), json_request("POST", &uri, json!({"note": "   "}))).await;
    assert_eq!(status, StatusCode::BAD_REQUEST);
}

#[tokio::test]
async fn history_is_listed() {
    let (status, body) = get_json(app(), &format!("/api/v1/alerts/{ALERT_ID}/events")).await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(body[0]["kind"], "nota");
    assert_eq!(body[0]["at"], "2026-12-10T12:00:00.000Z");
}

#[tokio::test]
async fn stream_needs_a_session_and_speaks_sse() {
    let request = Request::get("/api/v1/stream")
        .body(Body::empty())
        .unwrap_or_default();
    assert_eq!(send(app(), request).await.0, StatusCode::UNAUTHORIZED);

    let request = Request::get("/api/v1/stream")
        .header(COOKIE, format!("nids_session={TOKEN}"))
        .body(Body::empty())
        .unwrap_or_default();
    let response = match app().oneshot(request).await {
        Ok(r) => r,
        Err(never) => match never {},
    };
    assert_eq!(response.status(), StatusCode::OK);
    let content_type = response
        .headers()
        .get(CONTENT_TYPE)
        .and_then(|v| v.to_str().ok())
        .unwrap_or_default();
    assert!(
        content_type.starts_with("text/event-stream"),
        "{content_type}"
    );
}

#[tokio::test]
async fn stream_events_carry_name_and_alert_json() {
    use axum::response::IntoResponse as _;
    use axum::response::sse::Sse;
    let broadcast = AlertBroadcast::default();
    let body = Sse::new(crate::stream::events(broadcast.subscribe()))
        .into_response()
        .into_body();
    nids_application::alerts::AlertNotifier::publish(
        &broadcast,
        AlertNotice::Created(sample_alert()),
    );
    // Se lee el primer trozo del cuerpo: el texto exacto que recibe el navegador.
    let mut body = body;
    let frame = body.frame().await;
    let bytes = frame
        .and_then(|f| f.ok())
        .and_then(|f| f.into_data().ok())
        .unwrap_or_default();
    let text = String::from_utf8_lossy(&bytes);
    assert!(
        text.starts_with(
            "event: alert.created
"
        ),
        "{text}"
    );
    assert!(
        text.contains(&format!("\"alert_id\":\"{ALERT_ID}\"")),
        "{text}"
    );
    assert!(text.contains("\"status\":\"nueva\""), "{text}");
}

#[tokio::test]
async fn traffic_series_has_no_gaps_and_marks_peaks() {
    let (status, body) = get_json(app(), "/api/v1/traffic/series").await;
    assert_eq!(status, StatusCode::OK, "{body}");
    assert_eq!(body["step"], "minute");
    let points = body["points"].as_array().cloned().unwrap_or_default();
    assert_eq!(points.len(), 24 * 60);
    assert_eq!(points[0]["total_bytes"], 1000);
    assert_eq!(points[0]["peak"], true);
    assert_eq!(points[1]["total_bytes"], 0);
}

#[tokio::test]
async fn traffic_series_rejects_bad_step() {
    let (status, body) = get_json(app(), "/api/v1/traffic/series?step=second").await;
    assert_eq!(status, StatusCode::BAD_REQUEST);
    assert!(body["error"].is_string());
}

#[tokio::test]
async fn traffic_tops_are_pages() {
    let (status, body) = get_json(app(), "/api/v1/traffic/top-hosts").await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(body["items"][0]["total_bytes"], 100);
    assert_eq!(body["total"], 1);
    let (status, body) = get_json(app(), "/api/v1/traffic/top-conversations").await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(body["items"][0]["duration_s"], 1.5);
    assert_eq!(body["items"][0]["dst_ip"], "8.8.8.8");
}

#[tokio::test]
async fn overview_has_the_cards() {
    let (status, body) = get_json(app(), "/api/v1/overview").await;
    assert_eq!(status, StatusCode::OK, "{body}");
    assert_eq!(body["pending_alerts"], 2);
    assert_eq!(body["attacks_by_label"][0]["label"], "PortScan");
    assert_eq!(body["active_devices"], 5);
}

#[tokio::test]
async fn unknown_country_is_shown_as_unknown() {
    let (status, body) = get_json(app(), "/api/v1/destinations/countries").await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(body["items"][0]["country"], "desconocido");
}

#[tokio::test]
async fn devices_show_vendor_and_404_when_missing() {
    let (status, body) = get_json(app(), &format!("/api/v1/devices/{DEVICE_MAC}")).await;
    assert_eq!(status, StatusCode::OK, "{body}");
    // Sin lista de fabricantes: desconocido.
    assert_eq!(body["vendor"], "desconocido");
    assert_eq!(body["hostname"], "Galaxy-A54");
    // Mayúsculas en la URL: es la misma MAC.
    let upper = DEVICE_MAC.to_uppercase();
    assert_eq!(
        get_json(app(), &format!("/api/v1/devices/{upper}")).await.0,
        StatusCode::OK
    );
    let (status, _) = get_json(app(), "/api/v1/devices/aa:bb:cc:dd:ee:ff").await;
    assert_eq!(status, StatusCode::NOT_FOUND);
    // Un dispositivo sin IPs conocidas no tiene conversaciones.
    let (status, body) = get_json(
        app(),
        &format!("/api/v1/devices/{DEVICE_MAC}/conversations"),
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(body["total"], 0);
}

#[tokio::test]
async fn export_is_jsonl_and_not_taken_for_an_alert_id() {
    let request = Request::get("/api/v1/alerts/export")
        .header(COOKIE, format!("nids_session={TOKEN}"))
        .body(Body::empty())
        .unwrap_or_default();
    let response = match app().oneshot(request).await {
        Ok(r) => r,
        Err(never) => match never {},
    };
    assert_eq!(response.status(), StatusCode::OK);
    assert_eq!(
        response
            .headers()
            .get(CONTENT_TYPE)
            .and_then(|v| v.to_str().ok()),
        Some("application/x-ndjson")
    );
    let bytes = response
        .into_body()
        .collect()
        .await
        .map(|b| b.to_bytes())
        .unwrap_or_default();
    let text = String::from_utf8_lossy(&bytes);
    let lines: Vec<Value> = text
        .lines()
        .filter_map(|l| serde_json::from_str(l).ok())
        .collect();
    assert_eq!(lines.len(), 1);
    assert_eq!(lines[0]["alert_id"], ALERT_ID);
    assert_eq!(lines[0]["status"], "revisada");
    assert_eq!(lines[0]["events"][0]["kind"], "estado");
}
