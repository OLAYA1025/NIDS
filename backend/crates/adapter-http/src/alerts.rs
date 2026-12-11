//! Rutas de alertas: lista, detalle, flujos, cambio de estado, notas e
//! historial.

use std::net::IpAddr;

use axum::extract::rejection::{JsonRejection, PathRejection, QueryRejection};
use axum::extract::{Path, Query, State};
use axum::http::StatusCode;
use axum::{Extension, Json};
use chrono::{DateTime, Utc};
use nids_application::alerts::ListAlerts;
use serde::Deserialize;
use utoipa::{IntoParams, ToSchema};
use uuid::Uuid;

use crate::AppState;
use crate::auth::CurrentUser;
use crate::dto::{
    AlertDetailDto, AlertDto, AlertEventDto, FlowAlertDto, LabelDto, PageDto, StatusDto,
};
use crate::error::{ApiError, ErrorDto};

/// Parámetros de `GET /alerts`. Todos opcionales.
#[derive(Debug, Deserialize, IntoParams)]
#[into_params(parameter_in = Query)]
pub struct AlertListParams {
    /// Desde (ISO 8601). Por defecto, 24 h antes de `to`.
    #[param(value_type = Option<String>, example = "2026-12-03T00:00:00.000Z")]
    pub from: Option<DateTime<Utc>>,
    /// Hasta, sin incluir (ISO 8601). Por defecto, ahora.
    #[param(value_type = Option<String>)]
    pub to: Option<DateTime<Utc>>,
    #[param(inline)]
    pub status: Option<StatusDto>,
    #[param(inline)]
    pub label: Option<LabelDto>,
    /// IP del atacante, de la víctima o del objetivo.
    #[param(value_type = Option<String>, example = "192.168.50.200")]
    pub ip: Option<IpAddr>,
    /// Página, desde 1. Por defecto 1.
    pub page: Option<u32>,
    /// Filas por página, de 1 a 500. Por defecto 50.
    pub page_size: Option<u32>,
}

/// Paginación sola (para los flujos de una alerta).
#[derive(Debug, Deserialize, IntoParams)]
#[into_params(parameter_in = Query)]
pub struct PageParams {
    /// Página, desde 1. Por defecto 1.
    pub page: Option<u32>,
    /// Filas por página, de 1 a 500. Por defecto 50.
    pub page_size: Option<u32>,
}

/// Lista de alertas, de la más reciente a la más antigua.
#[utoipa::path(
    get,
    path = "/api/v1/alerts",
    tag = "alertas",
    params(AlertListParams),
    responses(
        (status = 200, body = PageDto<AlertDto>),
        (status = 400, body = ErrorDto, description = "Parámetros no válidos"),
        (status = 401, body = ErrorDto, description = "Sin sesión"),
    )
)]
pub async fn list(
    State(state): State<AppState>,
    params: Result<Query<AlertListParams>, QueryRejection>,
) -> Result<Json<PageDto<AlertDto>>, ApiError> {
    let Query(p) = params?;
    let page = state
        .alerts
        .list(ListAlerts {
            from: p.from,
            to: p.to,
            status: p.status.map(Into::into),
            label: p.label.map(Into::into),
            ip: p.ip,
            page: p.page,
            page_size: p.page_size,
        })
        .await?;
    Ok(Json(PageDto::from_page(page, AlertDto::from)))
}

/// Detalle de una alerta.
#[utoipa::path(
    get,
    path = "/api/v1/alerts/{id}",
    tag = "alertas",
    params(("id" = Uuid, Path, description = "alert_id")),
    responses(
        (status = 200, body = AlertDetailDto),
        (status = 404, body = ErrorDto, description = "No existe"),
        (status = 401, body = ErrorDto, description = "Sin sesión"),
    )
)]
pub async fn detail(
    State(state): State<AppState>,
    id: Result<Path<Uuid>, PathRejection>,
) -> Result<Json<AlertDetailDto>, ApiError> {
    let Path(id) = id?;
    Ok(Json(state.alerts.get(id).await?.into()))
}

/// Flujos de una alerta: los de su `flow_ids` más los que traen su
/// `alert_id`, sin repetir, por orden de hora.
#[utoipa::path(
    get,
    path = "/api/v1/alerts/{id}/flows",
    tag = "alertas",
    params(("id" = Uuid, Path, description = "alert_id"), PageParams),
    responses(
        (status = 200, body = PageDto<FlowAlertDto>),
        (status = 404, body = ErrorDto, description = "No existe la alerta"),
        (status = 401, body = ErrorDto, description = "Sin sesión"),
    )
)]
pub async fn flows(
    State(state): State<AppState>,
    id: Result<Path<Uuid>, PathRejection>,
    params: Result<Query<PageParams>, QueryRejection>,
) -> Result<Json<PageDto<FlowAlertDto>>, ApiError> {
    let Path(id) = id?;
    let Query(p) = params?;
    let page = state.alerts.flows(id, p.page, p.page_size).await?;
    Ok(Json(PageDto::from_page(page, FlowAlertDto::from)))
}

/// Cuerpo de `PATCH /alerts/{id}`.
#[derive(Debug, Deserialize, ToSchema)]
#[serde(deny_unknown_fields)]
pub struct StatusChangeDto {
    pub status: StatusDto,
    /// Nota opcional que acompaña al cambio.
    #[schema(example = "Era el escaneo programado del NAS")]
    pub note: Option<String>,
}

/// Cuerpo de `POST /alerts/{id}/notes`.
#[derive(Debug, Deserialize, ToSchema)]
#[serde(deny_unknown_fields)]
pub struct NoteDto {
    #[schema(example = "Pregunto al dueño del equipo")]
    pub note: String,
}

/// Cambia el estado de una alerta (con nota opcional) y lo deja en el
/// historial. Avisa por `/stream` con `alert.updated`.
#[utoipa::path(
    patch,
    path = "/api/v1/alerts/{id}",
    tag = "alertas",
    params(("id" = Uuid, Path, description = "alert_id")),
    request_body = StatusChangeDto,
    responses(
        (status = 200, body = AlertDetailDto, description = "La alerta ya cambiada"),
        (status = 400, body = ErrorDto, description = "Estado o nota no válidos"),
        (status = 404, body = ErrorDto, description = "No existe la alerta"),
        (status = 401, body = ErrorDto, description = "Sin sesión"),
    )
)]
pub async fn change_status(
    State(state): State<AppState>,
    Extension(CurrentUser(user)): Extension<CurrentUser>,
    id: Result<Path<Uuid>, PathRejection>,
    body: Result<Json<StatusChangeDto>, JsonRejection>,
) -> Result<Json<AlertDetailDto>, ApiError> {
    let Path(id) = id?;
    let Json(body) = body?;
    let record = state
        .alerts
        .change_status(id, body.status.into(), body.note.as_deref(), &user)
        .await?;
    Ok(Json(record.into()))
}

/// Añade una nota sin cambiar el estado. Avisa por `/stream` con
/// `alert.updated`.
#[utoipa::path(
    post,
    path = "/api/v1/alerts/{id}/notes",
    tag = "alertas",
    params(("id" = Uuid, Path, description = "alert_id")),
    request_body = NoteDto,
    responses(
        (status = 201, body = AlertEventDto, description = "La entrada creada en el historial"),
        (status = 400, body = ErrorDto, description = "Nota vacía o demasiado larga"),
        (status = 404, body = ErrorDto, description = "No existe la alerta"),
        (status = 401, body = ErrorDto, description = "Sin sesión"),
    )
)]
pub async fn add_note(
    State(state): State<AppState>,
    Extension(CurrentUser(user)): Extension<CurrentUser>,
    id: Result<Path<Uuid>, PathRejection>,
    body: Result<Json<NoteDto>, JsonRejection>,
) -> Result<(StatusCode, Json<AlertEventDto>), ApiError> {
    let Path(id) = id?;
    let Json(body) = body?;
    let event = state.alerts.add_note(id, &body.note, &user).await?;
    Ok((StatusCode::CREATED, Json(event.into())))
}

/// Historial de una alerta (cambios de estado y notas), del más antiguo al
/// más reciente.
#[utoipa::path(
    get,
    path = "/api/v1/alerts/{id}/events",
    tag = "alertas",
    params(("id" = Uuid, Path, description = "alert_id")),
    responses(
        (status = 200, body = Vec<AlertEventDto>),
        (status = 404, body = ErrorDto, description = "No existe la alerta"),
        (status = 401, body = ErrorDto, description = "Sin sesión"),
    )
)]
pub async fn events(
    State(state): State<AppState>,
    id: Result<Path<Uuid>, PathRejection>,
) -> Result<Json<Vec<AlertEventDto>>, ApiError> {
    let Path(id) = id?;
    let events = state.alerts.events(id).await?;
    Ok(Json(events.into_iter().map(Into::into).collect()))
}
