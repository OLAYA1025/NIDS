//! Rutas de tráfico: `GET /traffic/series`, `/traffic/top-hosts` y
//! `/traffic/top-conversations`.

use axum::Json;
use axum::extract::rejection::QueryRejection;
use axum::extract::{Query, State};
use chrono::{DateTime, Utc};
use nids_application::traffic::TrafficQuery;
use nids_domain::traffic::{ConversationTraffic, HostTraffic, Series, SeriesPoint, Step};
use serde::{Deserialize, Serialize};
use utoipa::{IntoParams, ToSchema};

use crate::AppState;
use crate::dto::{PageDto, iso_ms};
use crate::error::{ApiError, ErrorDto};

/// Tamaño de cada intervalo.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "snake_case")]
pub enum StepDto {
    Minute,
    Hour,
}

impl From<StepDto> for Step {
    fn from(s: StepDto) -> Self {
        match s {
            StepDto::Minute => Step::Minute,
            StepDto::Hour => Step::Hour,
        }
    }
}

impl From<Step> for StepDto {
    fn from(s: Step) -> Self {
        match s {
            Step::Minute => StepDto::Minute,
            Step::Hour => StepDto::Hour,
        }
    }
}

/// Parámetros de las rutas de tráfico. Todos opcionales.
#[derive(Debug, Deserialize, IntoParams)]
#[into_params(parameter_in = Query)]
pub struct TrafficParams {
    /// Desde (ISO 8601). Por defecto, 24 h antes de `to`.
    #[param(value_type = Option<String>, example = "2026-12-03T00:00:00.000Z")]
    pub from: Option<DateTime<Utc>>,
    /// Hasta, sin incluir (ISO 8601). Por defecto, ahora.
    #[param(value_type = Option<String>)]
    pub to: Option<DateTime<Utc>>,
    /// `minute` u `hour`. Por defecto `minute` hasta 7 días y `hour` si el
    /// rango es mayor.
    pub step: Option<StepDto>,
    /// Página (desde 1). Solo en los "top".
    pub page: Option<u32>,
    /// Elementos por página (1 a 500, por defecto 50). Solo en los "top".
    pub page_size: Option<u32>,
}

impl From<TrafficParams> for TrafficQuery {
    fn from(p: TrafficParams) -> Self {
        TrafficQuery {
            from: p.from,
            to: p.to,
            step: p.step.map(Into::into),
            page: p.page,
            page_size: p.page_size,
        }
    }
}

/// Un intervalo de la serie. Subida y bajada desde el punto de vista de la
/// LAN.
#[derive(Debug, Serialize, ToSchema)]
pub struct SeriesPointDto {
    /// Principio del intervalo.
    #[schema(example = "2026-12-03T14:05:00.000Z")]
    pub ts: String,
    pub up_bytes: u64,
    pub down_bytes: u64,
    pub total_bytes: u64,
    pub up_packets: u64,
    pub down_packets: u64,
    pub total_packets: u64,
    /// Flujos que empiezan en el intervalo.
    pub flows: u64,
    /// `true` si `total_bytes` supera la media del rango más 2 desviaciones
    /// típicas.
    pub peak: bool,
}

impl From<SeriesPoint> for SeriesPointDto {
    fn from(p: SeriesPoint) -> Self {
        Self {
            ts: iso_ms(p.bucket),
            up_bytes: p.volume.up_bytes,
            down_bytes: p.volume.down_bytes,
            total_bytes: p.volume.bytes(),
            up_packets: p.volume.up_packets,
            down_packets: p.volume.down_packets,
            total_packets: p.volume.packets(),
            flows: p.flows,
            peak: p.peak,
        }
    }
}

/// Serie de tráfico total, sin huecos (los intervalos sin tráfico van a 0).
#[derive(Debug, Serialize, ToSchema)]
pub struct SeriesDto {
    pub step: StepDto,
    /// Media de `total_bytes` por intervalo.
    pub mean_bytes: f64,
    /// Media + 2 desviaciones típicas: un intervalo por encima es un pico.
    pub threshold_bytes: f64,
    pub points: Vec<SeriesPointDto>,
}

impl From<Series> for SeriesDto {
    fn from(s: Series) -> Self {
        Self {
            step: s.step.into(),
            mean_bytes: s.mean_bytes,
            threshold_bytes: s.threshold_bytes,
            points: s.points.into_iter().map(Into::into).collect(),
        }
    }
}

/// Tráfico de un host de la LAN: lo que envía (subida) y recibe (bajada).
#[derive(Debug, Serialize, ToSchema)]
pub struct HostTrafficDto {
    #[schema(example = "192.168.50.56")]
    pub ip: String,
    #[schema(example = "cc:eb:5e:18:a2:6f")]
    pub mac: String,
    pub up_bytes: u64,
    pub down_bytes: u64,
    pub total_bytes: u64,
    pub up_packets: u64,
    pub down_packets: u64,
    pub flows: u64,
}

impl From<HostTraffic> for HostTrafficDto {
    fn from(h: HostTraffic) -> Self {
        Self {
            ip: h.ip.to_string(),
            mac: h.mac,
            up_bytes: h.volume.up_bytes,
            down_bytes: h.volume.down_bytes,
            total_bytes: h.volume.bytes(),
            up_packets: h.volume.up_packets,
            down_packets: h.volume.down_packets,
            flows: h.flows,
        }
    }
}

/// Una pareja cliente -> servidor.
#[derive(Debug, Serialize, ToSchema)]
pub struct ConversationDto {
    /// Cliente (quien abre la conexión).
    pub src_ip: String,
    /// Servidor.
    pub dst_ip: String,
    /// Bytes de los dos sentidos.
    pub bytes: u64,
    pub packets: u64,
    pub flows: u64,
    /// Primer paquete visto en el rango.
    pub first_ts: String,
    /// Último paquete visto en el rango.
    pub last_ts: String,
    /// `last_ts - first_ts`, en segundos.
    pub duration_s: f64,
}

impl From<ConversationTraffic> for ConversationDto {
    fn from(c: ConversationTraffic) -> Self {
        #[allow(clippy::cast_precision_loss)]
        let duration_s = (c.last_ts - c.first_ts).num_milliseconds() as f64 / 1000.0;
        Self {
            src_ip: c.src_ip.to_string(),
            dst_ip: c.dst_ip.to_string(),
            bytes: c.bytes,
            packets: c.packets,
            flows: c.flows,
            first_ts: iso_ms(c.first_ts),
            last_ts: iso_ms(c.last_ts),
            duration_s,
        }
    }
}

/// Bytes y paquetes por intervalo, con subida y bajada y los picos
/// marcados. Excluye multicast y broadcast.
#[utoipa::path(
    get,
    path = "/api/v1/traffic/series",
    tag = "tráfico",
    params(TrafficParams),
    responses(
        (status = 200, body = SeriesDto),
        (status = 400, body = ErrorDto, description = "Parámetros no válidos o demasiados puntos"),
        (status = 401, body = ErrorDto, description = "Sin sesión"),
    )
)]
pub async fn series(
    State(state): State<AppState>,
    params: Result<Query<TrafficParams>, QueryRejection>,
) -> Result<Json<SeriesDto>, ApiError> {
    let Query(params) = params?;
    Ok(Json(state.traffic.series(params.into()).await?.into()))
}

/// Hosts de la LAN ordenados por bytes (subida + bajada).
#[utoipa::path(
    get,
    path = "/api/v1/traffic/top-hosts",
    tag = "tráfico",
    params(TrafficParams),
    responses(
        (status = 200, body = PageDto<HostTrafficDto>),
        (status = 400, body = ErrorDto),
        (status = 401, body = ErrorDto, description = "Sin sesión"),
    )
)]
pub async fn top_hosts(
    State(state): State<AppState>,
    params: Result<Query<TrafficParams>, QueryRejection>,
) -> Result<Json<PageDto<HostTrafficDto>>, ApiError> {
    let Query(params) = params?;
    let page = state.traffic.top_hosts(params.into()).await?;
    Ok(Json(PageDto::from_page(page, Into::into)))
}

/// Parejas cliente -> servidor ordenadas por bytes, con flujos y duración.
#[utoipa::path(
    get,
    path = "/api/v1/traffic/top-conversations",
    tag = "tráfico",
    params(TrafficParams),
    responses(
        (status = 200, body = PageDto<ConversationDto>),
        (status = 400, body = ErrorDto),
        (status = 401, body = ErrorDto, description = "Sin sesión"),
    )
)]
pub async fn top_conversations(
    State(state): State<AppState>,
    params: Result<Query<TrafficParams>, QueryRejection>,
) -> Result<Json<PageDto<ConversationDto>>, ApiError> {
    let Query(params) = params?;
    let page = state.traffic.top_conversations(params.into()).await?;
    Ok(Json(PageDto::from_page(page, Into::into)))
}
