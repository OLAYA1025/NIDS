//! Tipos JSON de la API (*DTO*, *Data Transfer Object*) y sus conversiones
//! desde el dominio.
//!
//! `ToSchema` (de `utoipa`) los describe en el OpenAPI de `/api/docs`, del que
//! el frontend genera sus tipos de TypeScript.

use chrono::{DateTime, SecondsFormat, Utc};
use nids_domain::alert::{AlertRecord, AlertStatus};
use nids_domain::contract::{AlertRole, AttackLabel, FlowAlert};
use nids_domain::query::Page;
use serde::{Deserialize, Serialize};
use utoipa::ToSchema;
use uuid::Uuid;

/// Formato de horas del contrato: `2026-12-10T12:00:00.000Z`.
pub fn iso_ms(t: DateTime<Utc>) -> String {
    t.to_rfc3339_opts(SecondsFormat::Millis, true)
}

/// Una página de resultados. `total` = filas que cumplen el filtro.
#[derive(Debug, Serialize, ToSchema)]
pub struct PageDto<T: ToSchema> {
    pub items: Vec<T>,
    /// Página devuelta, empezando en 1.
    pub page: u32,
    pub page_size: u32,
    pub total: u64,
}

impl<T: ToSchema> PageDto<T> {
    pub fn from_page<U>(page: Page<U>, f: impl FnMut(U) -> T) -> Self {
        let page = page.map(f);
        Self {
            items: page.items,
            page: page.page,
            page_size: page.page_size,
            total: page.total,
        }
    }
}

/// Estado de revisión de una alerta.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "snake_case")]
pub enum StatusDto {
    Nueva,
    Revisada,
    FalsaAlarma,
}

impl From<AlertStatus> for StatusDto {
    fn from(s: AlertStatus) -> Self {
        match s {
            AlertStatus::Nueva => Self::Nueva,
            AlertStatus::Revisada => Self::Revisada,
            AlertStatus::FalsaAlarma => Self::FalsaAlarma,
        }
    }
}

impl From<StatusDto> for AlertStatus {
    fn from(s: StatusDto) -> Self {
        match s {
            StatusDto::Nueva => Self::Nueva,
            StatusDto::Revisada => Self::Revisada,
            StatusDto::FalsaAlarma => Self::FalsaAlarma,
        }
    }
}

/// Clase de ataque.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
pub enum LabelDto {
    PortScan,
    DoS,
    DDoS,
    FuerzaBruta,
}

impl From<AttackLabel> for LabelDto {
    fn from(l: AttackLabel) -> Self {
        match l {
            AttackLabel::PortScan => Self::PortScan,
            AttackLabel::DoS => Self::DoS,
            AttackLabel::DDoS => Self::DDoS,
            AttackLabel::FuerzaBruta => Self::FuerzaBruta,
        }
    }
}

impl From<LabelDto> for AttackLabel {
    fn from(l: LabelDto) -> Self {
        match l {
            LabelDto::PortScan => Self::PortScan,
            LabelDto::DoS => Self::DoS,
            LabelDto::DDoS => Self::DDoS,
            LabelDto::FuerzaBruta => Self::FuerzaBruta,
        }
    }
}

/// Papel de `ip`: `origen` (atacante) o `destino` (víctima de varios atacantes).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, ToSchema)]
#[serde(rename_all = "snake_case")]
pub enum RoleDto {
    Origen,
    Destino,
}

impl From<AlertRole> for RoleDto {
    fn from(r: AlertRole) -> Self {
        match r {
            AlertRole::Origen => Self::Origen,
            AlertRole::Destino => Self::Destino,
        }
    }
}

/// Una alerta agregada (un ataque) con su estado de revisión. Los campos del
/// modelo son de solo lectura; significan lo mismo que en `alerts.jsonl`
/// (ver `docs/fase2/contrato.md`).
#[derive(Debug, Serialize, ToSchema)]
pub struct AlertDto {
    pub alert_id: Uuid,
    /// Hora de emisión (ISO 8601, UTC, milisegundos).
    pub ts: String,
    pub label: LabelDto,
    pub role: RoleDto,
    /// Atacante (`role` = `origen`) o víctima (`role` = `destino`).
    pub ip: String,
    /// Objetivo concreto, cuando la alerta lo incluye (`FuerzaBruta`).
    pub target: Option<String>,
    /// Flujos de la ventana que disparó la alerta.
    pub flows: u32,
    /// Confianza media del modelo, de 0 a 1.
    pub confidence: f64,
    pub first_ts: String,
    pub last_ts: String,
    /// Puertos de destino distintos (como mucho 10).
    pub dst_ports: Vec<u16>,
    /// IPs distintas al otro lado.
    pub peers: u32,
    pub status: StatusDto,
}

impl From<AlertRecord> for AlertDto {
    fn from(r: AlertRecord) -> Self {
        let a = r.alert;
        Self {
            alert_id: a.alert_id,
            ts: iso_ms(a.ts),
            label: a.label.into(),
            role: a.role.into(),
            ip: a.ip.to_string(),
            target: a.target.map(|t| t.to_string()),
            flows: a.flows,
            confidence: a.confidence,
            first_ts: iso_ms(a.first_ts),
            last_ts: iso_ms(a.last_ts),
            dst_ports: a.dst_ports,
            peers: a.peers,
            status: r.status.into(),
        }
    }
}

/// Detalle de una alerta: lo mismo que en la lista más los `flow_ids`.
#[derive(Debug, Serialize, ToSchema)]
pub struct AlertDetailDto {
    #[serde(flatten)]
    pub alert: AlertDto,
    /// `flow_id` de la ventana que disparó la alerta.
    pub flow_ids: Vec<Uuid>,
}

impl From<AlertRecord> for AlertDetailDto {
    fn from(r: AlertRecord) -> Self {
        let flow_ids = r.alert.flow_ids.clone();
        Self {
            alert: r.into(),
            flow_ids,
        }
    }
}

/// Un flujo marcado como ataque. `src` es el atacante (cliente) y `dst` el
/// objetivo (servidor).
#[derive(Debug, Serialize, ToSchema)]
pub struct FlowAlertDto {
    pub flow_id: Uuid,
    /// Hora del último paquete del flujo.
    pub ts: String,
    pub src_ip: String,
    pub src_port: u16,
    pub dst_ip: String,
    pub dst_port: u16,
    /// Protocolo IP: 6 TCP, 17 UDP, 1 ICMP.
    pub protocol: u8,
    pub label: LabelDto,
    pub confidence: f64,
    /// Alerta a la que el detector lo asoció al escribirlo, si la había.
    pub alert_id: Option<Uuid>,
}

impl From<FlowAlert> for FlowAlertDto {
    fn from(f: FlowAlert) -> Self {
        Self {
            flow_id: f.flow_id,
            ts: iso_ms(f.ts),
            src_ip: f.src_ip.to_string(),
            src_port: f.src_port,
            dst_ip: f.dst_ip.to_string(),
            dst_port: f.dst_port,
            protocol: f.protocol,
            label: f.label.into(),
            confidence: f.confidence,
            alert_id: f.alert_id,
        }
    }
}

/// Tipo de entrada del historial.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, ToSchema)]
#[serde(rename_all = "snake_case")]
pub enum EventKindDto {
    Estado,
    Nota,
}

impl From<nids_domain::alert::EventKind> for EventKindDto {
    fn from(k: nids_domain::alert::EventKind) -> Self {
        use nids_domain::alert::EventKind;
        match k {
            EventKind::Estado => Self::Estado,
            EventKind::Nota => Self::Nota,
        }
    }
}

/// Entrada del historial de una alerta.
#[derive(Debug, Serialize, ToSchema)]
pub struct AlertEventDto {
    pub id: i64,
    pub kind: EventKindDto,
    /// Estado nuevo (solo en `estado`).
    pub status: Option<StatusDto>,
    pub note: Option<String>,
    #[schema(example = "admin")]
    pub username: String,
    #[schema(example = "2026-12-03T14:05:00.000Z")]
    pub at: String,
}

impl From<nids_domain::alert::AlertEvent> for AlertEventDto {
    fn from(e: nids_domain::alert::AlertEvent) -> Self {
        Self {
            id: e.id,
            kind: e.kind.into(),
            status: e.status.map(Into::into),
            note: e.note,
            username: e.username,
            at: iso_ms(e.at),
        }
    }
}
