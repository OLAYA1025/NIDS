//! Rutas de la red: `/overview`, `/destinations/*`, `/devices*` y
//! `/alerts/export`.

use axum::Json;
use axum::extract::rejection::{PathRejection, QueryRejection};
use axum::extract::{Path, Query, State};
use axum::http::header::{CONTENT_DISPOSITION, CONTENT_TYPE};
use axum::response::{IntoResponse, Response};
use chrono::{DateTime, Utc};
use nids_application::network::{DeviceView, ExportItem, RangeQuery};
use nids_domain::network::{AsnStat, CountryStat, DomainStat, Overview, Vendor};
use serde::{Deserialize, Serialize};
use utoipa::{IntoParams, ToSchema};

use crate::AppState;
use crate::dto::{
    AlertDetailDto, AlertDto, AlertEventDto, FlowAlertDto, LabelDto, PageDto, iso_ms,
};
use crate::error::{ApiError, ErrorDto};
use crate::traffic::{ConversationDto, SeriesDto, TrafficParams};

/// Texto para lo que no se sabe (falta la base o la IP no está en ella).
pub const UNKNOWN: &str = "desconocido";

/// Rango y página. Todos opcionales.
#[derive(Debug, Deserialize, IntoParams)]
#[into_params(parameter_in = Query)]
pub struct RangeParams {
    /// Desde (ISO 8601). Por defecto, 24 h antes de `to`.
    #[param(value_type = Option<String>, example = "2026-12-03T00:00:00.000Z")]
    pub from: Option<DateTime<Utc>>,
    /// Hasta, sin incluir (ISO 8601). Por defecto, ahora.
    #[param(value_type = Option<String>)]
    pub to: Option<DateTime<Utc>>,
    /// Página, desde 1.
    pub page: Option<u32>,
    /// Filas por página, de 1 a 500. Por defecto 50.
    pub page_size: Option<u32>,
}

impl From<RangeParams> for RangeQuery {
    fn from(p: RangeParams) -> Self {
        RangeQuery {
            from: p.from,
            to: p.to,
            page: p.page,
            page_size: p.page_size,
        }
    }
}

// ------------------------------------------------------------------- DTOs

/// Ataques de una clase.
#[derive(Debug, Serialize, ToSchema)]
pub struct LabelCountDto {
    pub label: LabelDto,
    pub count: u64,
}

/// Tarjetas de la página de Resumen.
#[derive(Debug, Serialize, ToSchema)]
pub struct OverviewDto {
    /// Alertas del rango sin revisar.
    pub new_alerts: u64,
    /// Alertas sin revisar de cualquier fecha (contador de la barra).
    pub pending_alerts: u64,
    /// Ataques (alertas agregadas) del rango.
    pub attacks: u64,
    pub attacks_by_label: Vec<LabelCountDto>,
    /// Bytes de la red en el rango, sin multicast ni broadcast.
    pub total_bytes: u64,
    /// Dispositivos (MAC) con tráfico en el rango.
    pub active_devices: u64,
}

impl From<Overview> for OverviewDto {
    fn from(o: Overview) -> Self {
        Self {
            new_alerts: o.new_alerts,
            pending_alerts: o.pending_alerts,
            attacks: o.attacks,
            attacks_by_label: o
                .attacks_by_label
                .into_iter()
                .map(|(label, count)| LabelCountDto {
                    label: label.into(),
                    count,
                })
                .collect(),
            total_bytes: o.total_bytes,
            active_devices: o.active_devices,
        }
    }
}

/// Tráfico hacia un país.
#[derive(Debug, Serialize, ToSchema)]
pub struct CountryDto {
    /// Código ISO de dos letras, o `desconocido`.
    #[schema(example = "US")]
    pub country: String,
    pub bytes: u64,
    pub packets: u64,
    pub flows: u64,
    /// IPs distintas.
    pub ips: u64,
}

impl From<CountryStat> for CountryDto {
    fn from(c: CountryStat) -> Self {
        Self {
            country: c.country.unwrap_or_else(|| UNKNOWN.into()),
            bytes: c.bytes,
            packets: c.packets,
            flows: c.flows,
            ips: c.ips,
        }
    }
}

/// Tráfico hacia una red (ASN).
#[derive(Debug, Serialize, ToSchema)]
pub struct AsnDto {
    /// Número de AS; `null` si es desconocido.
    #[schema(example = 15169)]
    pub asn: Option<u32>,
    /// Nombre de la red, o `desconocido`.
    #[schema(example = "GOOGLE")]
    pub as_org: String,
    pub bytes: u64,
    pub packets: u64,
    pub flows: u64,
    pub ips: u64,
}

impl From<AsnStat> for AsnDto {
    fn from(a: AsnStat) -> Self {
        Self {
            asn: a.asn,
            as_org: a.as_org.unwrap_or_else(|| UNKNOWN.into()),
            bytes: a.bytes,
            packets: a.packets,
            flows: a.flows,
            ips: a.ips,
        }
    }
}

/// Consultas DNS a un dominio. No incluye el DNS cifrado (DoT y DoH).
#[derive(Debug, Serialize, ToSchema)]
pub struct DomainDto {
    #[schema(example = "www.google.com")]
    pub domain: String,
    pub queries: u64,
    /// Dispositivos distintos que lo consultaron.
    pub devices: u64,
    pub last_ts: String,
}

impl From<DomainStat> for DomainDto {
    fn from(d: DomainStat) -> Self {
        Self {
            domain: d.domain,
            queries: d.queries,
            devices: d.clients,
            last_ts: iso_ms(d.last_ts),
        }
    }
}

/// Qué se sabe del fabricante.
#[derive(Debug, Clone, Copy, Serialize, ToSchema)]
#[serde(rename_all = "snake_case")]
pub enum VendorKindDto {
    Conocido,
    Aleatoria,
    Desconocido,
}

/// Un dispositivo del inventario.
#[derive(Debug, Serialize, ToSchema)]
pub struct DeviceDto {
    #[schema(example = "00:16:32:4a:7e:15")]
    pub mac: String,
    /// Última IP conocida.
    pub ip: Option<String>,
    pub hostname: Option<String>,
    /// Nombre del fabricante, `aleatoria` o `desconocido`.
    #[schema(example = "Samsung Electronics Co.,Ltd")]
    pub vendor: String,
    pub vendor_kind: VendorKindDto,
    pub first_seen: String,
    pub last_seen: String,
    /// Bytes enviados y recibidos desde que se ve.
    pub total_bytes: u64,
    /// Tiene una concesión DHCP vigente.
    pub leased: bool,
}

impl From<DeviceView> for DeviceDto {
    fn from(v: DeviceView) -> Self {
        let (vendor, vendor_kind) = match v.vendor {
            Vendor::Known(name) => (name, VendorKindDto::Conocido),
            Vendor::Random => ("aleatoria".into(), VendorKindDto::Aleatoria),
            Vendor::Unknown => (UNKNOWN.into(), VendorKindDto::Desconocido),
        };
        let d = v.device;
        Self {
            mac: d.mac,
            ip: d.ip.map(|ip| ip.to_string()),
            hostname: d.hostname,
            vendor,
            vendor_kind,
            first_seen: iso_ms(d.first_seen),
            last_seen: iso_ms(d.last_seen),
            total_bytes: d.total_bytes,
            leased: d.leased,
        }
    }
}

/// Una línea de la exportación: la alerta, sus flujos y su historial.
#[derive(Debug, Serialize, ToSchema)]
pub struct ExportLineDto {
    #[serde(flatten)]
    pub alert: AlertDetailDto,
    pub flows: Vec<FlowAlertDto>,
    pub events: Vec<AlertEventDto>,
}

impl From<ExportItem> for ExportLineDto {
    fn from(e: ExportItem) -> Self {
        Self {
            alert: e.record.into(),
            flows: e.flows.into_iter().map(Into::into).collect(),
            events: e.events.into_iter().map(Into::into).collect(),
        }
    }
}

// ---------------------------------------------------------------- handlers

/// Las tres listas de destinos se escriben igual: una macro genera las
/// tres funciones (como una plantilla que se rellena al compilar).
macro_rules! ranked {
    ($name:ident, $path:literal, $doc:literal, $dto:ty) => {
        #[doc = $doc]
        #[utoipa::path(
                                    get,
                                    path = $path,
                                    tag = "destinos",
                                    params(RangeParams),
                                    responses(
                                        (status = 200, body = PageDto<$dto>),
                                        (status = 400, body = ErrorDto),
                                        (status = 401, body = ErrorDto, description = "Sin sesión"),
                                    )
                                )]
        pub async fn $name(
            State(state): State<AppState>,
            params: Result<Query<RangeParams>, QueryRejection>,
        ) -> Result<Json<PageDto<$dto>>, ApiError> {
            let Query(params) = params?;
            let page = state.network.$name(params.into()).await?;
            Ok(Json(PageDto::from_page(page, Into::into)))
        }
    };
}

ranked!(
    countries,
    "/api/v1/destinations/countries",
    "Países de destino por bytes. Con DB-IP Lite hay que citar a DB-IP (https://db-ip.com) en la página.",
    CountryDto
);
ranked!(
    asns,
    "/api/v1/destinations/asns",
    "Redes (ASN) de destino por bytes.",
    AsnDto
);
ranked!(
    domains,
    "/api/v1/destinations/domains",
    "Dominios por número de consultas DNS. No ve el DNS cifrado (DoT y DoH).",
    DomainDto
);

/// Tarjetas de la página de Resumen.
#[utoipa::path(
    get,
    path = "/api/v1/overview",
    tag = "red",
    params(RangeParams),
    responses(
        (status = 200, body = OverviewDto),
        (status = 400, body = ErrorDto),
        (status = 401, body = ErrorDto, description = "Sin sesión"),
    )
)]
pub async fn overview(
    State(state): State<AppState>,
    params: Result<Query<RangeParams>, QueryRejection>,
) -> Result<Json<OverviewDto>, ApiError> {
    let Query(params) = params?;
    Ok(Json(state.network.overview(params.into()).await?.into()))
}

/// Inventario, del visto más recientemente al más antiguo.
#[utoipa::path(
    get,
    path = "/api/v1/devices",
    tag = "dispositivos",
    params(RangeParams),
    responses(
        (status = 200, body = PageDto<DeviceDto>),
        (status = 400, body = ErrorDto),
        (status = 401, body = ErrorDto, description = "Sin sesión"),
    )
)]
pub async fn devices(
    State(state): State<AppState>,
    params: Result<Query<RangeParams>, QueryRejection>,
) -> Result<Json<PageDto<DeviceDto>>, ApiError> {
    let Query(params) = params?;
    let page = state.network.devices(params.into()).await?;
    Ok(Json(PageDto::from_page(page, Into::into)))
}

/// Detalle de un dispositivo.
#[utoipa::path(
    get,
    path = "/api/v1/devices/{mac}",
    tag = "dispositivos",
    params(("mac" = String, Path, description = "MAC, por ejemplo 00:16:32:4a:7e:15")),
    responses(
        (status = 200, body = DeviceDto),
        (status = 404, body = ErrorDto, description = "No existe el dispositivo"),
        (status = 401, body = ErrorDto, description = "Sin sesión"),
    )
)]
pub async fn device(
    State(state): State<AppState>,
    mac: Result<Path<String>, PathRejection>,
) -> Result<Json<DeviceDto>, ApiError> {
    let Path(mac) = mac?;
    Ok(Json(state.network.device(&mac).await?.into()))
}

/// Serie de tráfico de un dispositivo (su subida y bajada), con picos.
#[utoipa::path(
    get,
    path = "/api/v1/devices/{mac}/traffic",
    tag = "dispositivos",
    params(("mac" = String, Path), TrafficParams),
    responses(
        (status = 200, body = SeriesDto),
        (status = 404, body = ErrorDto, description = "No existe el dispositivo"),
        (status = 401, body = ErrorDto, description = "Sin sesión"),
    )
)]
pub async fn device_traffic(
    State(state): State<AppState>,
    mac: Result<Path<String>, PathRejection>,
    params: Result<Query<TrafficParams>, QueryRejection>,
) -> Result<Json<SeriesDto>, ApiError> {
    let Path(mac) = mac?;
    let Query(params) = params?;
    let series = state.network.device_traffic(&mac, params.into()).await?;
    Ok(Json(series.into()))
}

/// Conversaciones en las que participa el dispositivo.
#[utoipa::path(
    get,
    path = "/api/v1/devices/{mac}/conversations",
    tag = "dispositivos",
    params(("mac" = String, Path), RangeParams),
    responses(
        (status = 200, body = PageDto<ConversationDto>),
        (status = 404, body = ErrorDto, description = "No existe el dispositivo"),
        (status = 401, body = ErrorDto, description = "Sin sesión"),
    )
)]
pub async fn device_conversations(
    State(state): State<AppState>,
    mac: Result<Path<String>, PathRejection>,
    params: Result<Query<RangeParams>, QueryRejection>,
) -> Result<Json<PageDto<ConversationDto>>, ApiError> {
    let Path(mac) = mac?;
    let Query(params) = params?;
    let page = state
        .network
        .device_conversations(&mac, params.into())
        .await?;
    Ok(Json(PageDto::from_page(page, Into::into)))
}

/// Dominios que ha consultado el dispositivo.
#[utoipa::path(
    get,
    path = "/api/v1/devices/{mac}/domains",
    tag = "dispositivos",
    params(("mac" = String, Path), RangeParams),
    responses(
        (status = 200, body = PageDto<DomainDto>),
        (status = 404, body = ErrorDto, description = "No existe el dispositivo"),
        (status = 401, body = ErrorDto, description = "Sin sesión"),
    )
)]
pub async fn device_domains(
    State(state): State<AppState>,
    mac: Result<Path<String>, PathRejection>,
    params: Result<Query<RangeParams>, QueryRejection>,
) -> Result<Json<PageDto<DomainDto>>, ApiError> {
    let Path(mac) = mac?;
    let Query(params) = params?;
    let page = state.network.device_domains(&mac, params.into()).await?;
    Ok(Json(PageDto::from_page(page, Into::into)))
}

/// Alertas en las que aparece el dispositivo (como `ip` o como `target`).
#[utoipa::path(
    get,
    path = "/api/v1/devices/{mac}/alerts",
    tag = "dispositivos",
    params(("mac" = String, Path), RangeParams),
    responses(
        (status = 200, body = PageDto<AlertDto>),
        (status = 404, body = ErrorDto, description = "No existe el dispositivo"),
        (status = 401, body = ErrorDto, description = "Sin sesión"),
    )
)]
pub async fn device_alerts(
    State(state): State<AppState>,
    mac: Result<Path<String>, PathRejection>,
    params: Result<Query<RangeParams>, QueryRejection>,
) -> Result<Json<PageDto<AlertDto>>, ApiError> {
    let Path(mac) = mac?;
    let Query(params) = params?;
    let page = state.network.device_alerts(&mac, params.into()).await?;
    Ok(Json(PageDto::from_page(page, Into::into)))
}

/// Alertas revisadas y falsas alarmas del rango, con sus flujos y su
/// historial, en JSONL (un objeto JSON por línea, con la forma de
/// `ExportLineDto`). Servirán como etiquetas para ajustar el modelo.
#[utoipa::path(
    get,
    path = "/api/v1/alerts/export",
    tag = "alertas",
    params(RangeParams),
    responses(
        (status = 200, content_type = "application/x-ndjson", body = ExportLineDto,
         description = "Una línea por alerta"),
        (status = 400, body = ErrorDto),
        (status = 401, body = ErrorDto, description = "Sin sesión"),
    )
)]
pub async fn export(
    State(state): State<AppState>,
    params: Result<Query<RangeParams>, QueryRejection>,
) -> Result<Response, ApiError> {
    let Query(params) = params?;
    let items = state.network.export(params.into()).await?;
    let mut body = String::new();
    for item in items {
        let line = serde_json::to_string(&ExportLineDto::from(item)).map_err(|e| ApiError {
            status: axum::http::StatusCode::INTERNAL_SERVER_ERROR,
            message: format!("no se pudo exportar: {e}"),
        })?;
        body.push_str(&line);
        body.push('\n');
    }
    Ok((
        [
            (CONTENT_TYPE, "application/x-ndjson"),
            (
                CONTENT_DISPOSITION,
                "attachment; filename=\"nids-alertas-revisadas.jsonl\"",
            ),
        ],
        body,
    )
        .into_response())
}
