//! `/alerts`: los ataques detectados y sus flujos.

use std::net::IpAddr;

use axum::Json;
use axum::extract::State;
use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};
use sqlx::PgPool;
use utoipa::{IntoParams, ToSchema};
use uuid::Uuid;

use super::devices::Mac;
use super::error::{ApiError, ErrorBody};
use super::params::{Page, PageRequest, Path, Query, RangeFilter, check_range};

#[derive(Clone, Copy, Debug, Serialize, Deserialize, sqlx::Type, ToSchema)]
#[sqlx(type_name = "text")]
pub enum AttackLabel {
    PortScan,
    DoS,
    DDoS,
    FuerzaBruta,
}

#[derive(Clone, Copy, Debug, PartialEq, Serialize, sqlx::Type, ToSchema)]
#[serde(rename_all = "snake_case")]
#[sqlx(type_name = "text", rename_all = "snake_case")]
pub enum Role {
    Origen,
    Destino,
}

#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize, sqlx::Type, ToSchema)]
#[serde(rename_all = "snake_case")]
#[sqlx(type_name = "text", rename_all = "snake_case")]
pub enum AlertStatus {
    Nueva,
    Revisada,
    FalsaAlarma,
}

#[derive(Serialize, ToSchema)]
pub struct Alert {
    alert_id: Uuid,
    /// Hora de emisión.
    #[serde(serialize_with = "super::time::millis")]
    ts: DateTime<Utc>,
    label: AttackLabel,
    /// `origen` si `ip` es el atacante, `destino` si es la víctima.
    role: Role,
    #[schema(value_type = String)]
    ip: IpAddr,
    /// Objetivo concreto, si el detector lo da.
    #[schema(value_type = Option<String>, required = true)]
    target: Option<IpAddr>,
    /// Flujos de la ventana que disparó la alerta. Todos los del ataque: `/alerts/{id}/flows`.
    flows: i64,
    /// Confianza media del modelo, de 0 a 1.
    confidence: f64,
    #[serde(serialize_with = "super::time::millis")]
    first_ts: DateTime<Utc>,
    #[serde(serialize_with = "super::time::millis")]
    last_ts: DateTime<Utc>,
    /// Como mucho, los 10 puertos más bajos.
    dst_ports: Vec<i32>,
    /// IPs distintas al otro lado en la ventana que disparó la alerta.
    peers: i64,
    status: AlertStatus,
    attackers: Hosts,
    targets: Hosts,
}

/// Los equipos de un lado del ataque.
#[derive(Serialize, ToSchema)]
pub struct Hosts {
    /// Cuántos hay. Puede ser mayor que la lista.
    total: i64,
    /// Como mucho 10, primero los que tienen más flujos. Puede faltar alguno si
    /// sus flujos aún no han llegado.
    #[schema(value_type = Vec<String>)]
    ips: Vec<IpAddr>,
}

impl Hosts {
    /// Junta lo que dicen los flujos con lo que ya dice la alerta: la IP (`known`)
    /// o, si no la nombra, cuántas son (`at_least`).
    fn new(mut ips: Vec<IpAddr>, total: i64, known: Option<IpAddr>, at_least: i64) -> Self {
        if ips.is_empty() {
            ips.extend(known);
        }
        let total = total.max(at_least).max(ips.len() as i64);
        Self { total, ips }
    }
}

#[derive(Serialize, ToSchema)]
pub struct AlertDetail {
    #[serde(flatten)]
    pub alert: Alert,
    /// Los flujos de la ventana que disparó la alerta.
    flow_ids: Vec<Uuid>,
}

#[derive(Serialize, ToSchema)]
pub struct Flow {
    flow_id: Uuid,
    /// Hora del último paquete.
    #[serde(serialize_with = "super::time::millis")]
    ts: DateTime<Utc>,
    /// Cliente: el atacante.
    #[schema(value_type = String)]
    src_ip: IpAddr,
    src_port: i32,
    /// Servidor: el objetivo.
    #[schema(value_type = String)]
    dst_ip: IpAddr,
    dst_port: i32,
    /// Número de protocolo IP: 6 TCP, 17 UDP, 1 ICMP.
    protocol: i16,
    label: AttackLabel,
    confidence: f64,
}

#[derive(Default, Deserialize, IntoParams)]
#[into_params(parameter_in = Query)]
pub struct AlertFilter {
    status: Option<AlertStatus>,
    label: Option<AttackLabel>,
    /// IP exacta, en la alerta o en cualquiera de sus flujos.
    #[param(value_type = Option<String>)]
    ip: Option<IpAddr>,
    /// Desde esta hora, incluida (ISO 8601). Sin ella, desde el principio.
    from: Option<DateTime<Utc>>,
    /// Hasta esta hora, sin incluirla (ISO 8601).
    to: Option<DateTime<Utc>>,
    /// Empieza en 1.
    #[param(minimum = 1, default = 1)]
    page: Option<u32>,
    #[param(minimum = 1, maximum = 500, default = 50)]
    page_size: Option<u32>,
}

/// Lista de alertas, de la más nueva a la más vieja
#[utoipa::path(
    get,
    path = "/alerts",
    operation_id = "list_alerts",
    tag = "alertas",
    params(AlertFilter),
    responses((status = 200, body = Page<Alert>), (status = 400, body = ErrorBody))
)]
pub async fn list(
    State(pool): State<PgPool>,
    Query(filter): Query<AlertFilter>,
) -> Result<Json<Page<Alert>>, ApiError> {
    page_of(&pool, &filter, None).await.map(Json)
}

/// Las alertas que cumplen el filtro; con `mac`, solo en las que aparece.
pub async fn page_of(
    pool: &PgPool,
    filter: &AlertFilter,
    mac: Option<&Mac>,
) -> Result<Page<Alert>, ApiError> {
    let page = PageRequest::new(filter.page, filter.page_size)?;
    check_range(filter.from, filter.to)?;
    let total = count(pool, filter, mac).await?;
    let found = fetch(pool, None, filter, mac, page.limit(), page.offset()).await?;
    let items = found.into_iter().map(|detail| detail.alert).collect();
    Ok(page.of(items, total))
}

/// Una alerta
#[utoipa::path(
    get,
    path = "/alerts/{id}",
    operation_id = "get_alert",
    tag = "alertas",
    params(("id" = Uuid, Path, description = "`alert_id` de la alerta")),
    responses(
        (status = 200, body = AlertDetail),
        (status = 400, body = ErrorBody),
        (status = 404, body = ErrorBody)
    )
)]
pub async fn detail(
    State(pool): State<PgPool>,
    Path(id): Path<Uuid>,
) -> Result<Json<AlertDetail>, ApiError> {
    let alert = find(&pool, id).await?;
    alert.map(Json).ok_or(ApiError::NotFound)
}

/// Todos los flujos de una alerta, por orden de hora
///
/// Une los de su `flow_ids` con los que llegaron después, durante el mismo ataque.
#[utoipa::path(
    get,
    path = "/alerts/{id}/flows",
    operation_id = "list_alert_flows",
    tag = "alertas",
    params(("id" = Uuid, Path, description = "`alert_id` de la alerta"), RangeFilter),
    responses(
        (status = 200, body = Page<Flow>),
        (status = 400, body = ErrorBody),
        (status = 404, body = ErrorBody)
    )
)]
pub async fn flows(
    State(pool): State<PgPool>,
    Path(id): Path<Uuid>,
    Query(filter): Query<RangeFilter>,
) -> Result<Json<Page<Flow>>, ApiError> {
    let page = PageRequest::new(filter.page, filter.page_size)?;
    check_range(filter.from, filter.to)?;

    if !exists(&pool, id).await? {
        return Err(ApiError::NotFound);
    }

    let total = sqlx::query_scalar!(
        r#"SELECT count(*) AS "total!"
           FROM alert_flow JOIN flow_alert f USING (flow_id)
           WHERE alert_flow.alert_id = $1
             AND ($2::timestamptz IS NULL OR f.ts >= $2)
             AND ($3::timestamptz IS NULL OR f.ts < $3)"#,
        id,
        filter.from,
        filter.to
    )
    .fetch_one(&pool)
    .await?;
    let items = flows_of(&pool, id, &filter, page.limit(), page.offset()).await?;
    Ok(Json(page.of(items, total)))
}

/// Los flujos de una alerta, por orden de hora.
pub async fn flows_of(
    pool: &PgPool,
    id: Uuid,
    filter: &RangeFilter,
    limit: i64,
    offset: i64,
) -> sqlx::Result<Vec<Flow>> {
    sqlx::query_as!(
        Flow,
        r#"SELECT f.flow_id, f.ts, f.src_ip AS "src_ip: IpAddr", f.src_port,
                  f.dst_ip AS "dst_ip: IpAddr", f.dst_port, f.protocol,
                  f.label AS "label: AttackLabel", f.confidence
           FROM alert_flow JOIN flow_alert f USING (flow_id)
           WHERE alert_flow.alert_id = $1
             AND ($2::timestamptz IS NULL OR f.ts >= $2)
             AND ($3::timestamptz IS NULL OR f.ts < $3)
           ORDER BY f.ts, f.flow_id
           LIMIT $4 OFFSET $5"#,
        id,
        filter.from,
        filter.to,
        limit,
        offset
    )
    .fetch_all(pool)
    .await
}

pub async fn find(pool: &PgPool, id: Uuid) -> sqlx::Result<Option<AlertDetail>> {
    let found = fetch(pool, Some(id), &AlertFilter::default(), None, 1, 0).await?;
    Ok(found.into_iter().next())
}

pub async fn exists(pool: &PgPool, id: Uuid) -> sqlx::Result<bool> {
    sqlx::query_scalar!(
        r#"SELECT EXISTS (SELECT 1 FROM alert WHERE alert_id = $1) AS "exists!""#,
        id
    )
    .fetch_one(pool)
    .await
}

/// Cuántas alertas cumplen el filtro. Las condiciones son las mismas que en `fetch`.
async fn count(pool: &PgPool, filter: &AlertFilter, mac: Option<&Mac>) -> sqlx::Result<i64> {
    sqlx::query_scalar!(
        r#"SELECT count(*) AS "total!" FROM alert a
           WHERE ($1::text IS NULL OR a.status = $1)
             AND ($2::text IS NULL OR a.label = $2)
             AND ($3::inet IS NULL OR a.ip = $3 OR a.target = $3 OR EXISTS (
                    SELECT 1 FROM alert_flow JOIN flow_alert f USING (flow_id)
                    WHERE alert_flow.alert_id = a.alert_id AND $3 IN (f.src_ip, f.dst_ip)))
             AND ($4::timestamptz IS NULL OR a.ts >= $4)
             AND ($5::timestamptz IS NULL OR a.ts < $5)
             AND ($6::text IS NULL OR EXISTS (
                    SELECT 1 FROM device_address d
                    WHERE d.mac = $6::text::macaddr
                      AND a.ts >= d.since AND (d.until IS NULL OR a.ts < d.until)
                      AND (a.ip = d.ip OR a.target = d.ip OR EXISTS (
                            SELECT 1 FROM alert_flow JOIN flow_alert f USING (flow_id)
                            WHERE alert_flow.alert_id = a.alert_id
                              AND d.ip IN (f.src_ip, f.dst_ip)))))"#,
        filter.status as _,
        filter.label as _,
        filter.ip as _,
        filter.from,
        filter.to,
        mac.map(Mac::as_str)
    )
    .fetch_one(pool)
    .await
}

/// Alertas que cumplen el filtro, o solo la de `id`, con los equipos de cada lado.
async fn fetch(
    pool: &PgPool,
    id: Option<Uuid>,
    filter: &AlertFilter,
    mac: Option<&Mac>,
    limit: i64,
    offset: i64,
) -> sqlx::Result<Vec<AlertDetail>> {
    let rows = sqlx::query!(
        r#"WITH page AS (
               SELECT * FROM alert a
               WHERE ($1::text IS NULL OR a.status = $1)
                 AND ($2::text IS NULL OR a.label = $2)
                 AND ($3::inet IS NULL OR a.ip = $3 OR a.target = $3 OR EXISTS (
                        SELECT 1 FROM alert_flow JOIN flow_alert f USING (flow_id)
                        WHERE alert_flow.alert_id = a.alert_id AND $3 IN (f.src_ip, f.dst_ip)))
                 AND ($4::timestamptz IS NULL OR a.ts >= $4)
                 AND ($5::timestamptz IS NULL OR a.ts < $5)
                 AND ($6::uuid IS NULL OR a.alert_id = $6)
                 AND ($9::text IS NULL OR EXISTS (
                        SELECT 1 FROM device_address d
                        WHERE d.mac = $9::text::macaddr
                          AND a.ts >= d.since AND (d.until IS NULL OR a.ts < d.until)
                          AND (a.ip = d.ip OR a.target = d.ip OR EXISTS (
                                SELECT 1 FROM alert_flow JOIN flow_alert f USING (flow_id)
                                WHERE alert_flow.alert_id = a.alert_id
                                  AND d.ip IN (f.src_ip, f.dst_ip)))))
               ORDER BY a.ts DESC, a.alert_id
               LIMIT $7 OFFSET $8
           )
           SELECT a.alert_id, a.ts, a.label AS "label: AttackLabel", a.role AS "role: Role",
                  a.ip AS "ip: IpAddr", a.target AS "target: IpAddr", a.flows, a.confidence,
                  a.first_ts, a.last_ts, a.dst_ports, a.peers, a.flow_ids,
                  a.status AS "status: AlertStatus",
                  src.total AS "src_total!", src.ips AS "src_ips!: Vec<IpAddr>",
                  dst.total AS "dst_total!", dst.ips AS "dst_ips!: Vec<IpAddr>"
           FROM page a
           CROSS JOIN LATERAL (
               SELECT count(*) AS total,
                      coalesce((array_agg(ip ORDER BY n DESC, ip))[1:10], '{}') AS ips
               FROM (SELECT f.src_ip AS ip, count(*) AS n
                     FROM alert_flow JOIN flow_alert f USING (flow_id)
                     WHERE alert_flow.alert_id = a.alert_id GROUP BY f.src_ip) hosts
           ) src
           CROSS JOIN LATERAL (
               SELECT count(*) AS total,
                      coalesce((array_agg(ip ORDER BY n DESC, ip))[1:10], '{}') AS ips
               FROM (SELECT f.dst_ip AS ip, count(*) AS n
                     FROM alert_flow JOIN flow_alert f USING (flow_id)
                     WHERE alert_flow.alert_id = a.alert_id GROUP BY f.dst_ip) hosts
           ) dst
           ORDER BY a.ts DESC, a.alert_id"#,
        filter.status as _,
        filter.label as _,
        filter.ip as _,
        filter.from,
        filter.to,
        id,
        limit,
        offset,
        mac.map(Mac::as_str)
    )
    .fetch_all(pool)
    .await?;

    Ok(rows
        .into_iter()
        .map(|row| {
            let (attacker, target, attackers_min, targets_min) = match row.role {
                Role::Origen => (Some(row.ip), row.target, 1, row.peers),
                Role::Destino => (None, Some(row.ip), row.peers, 1),
            };
            AlertDetail {
                alert: Alert {
                    alert_id: row.alert_id,
                    ts: row.ts,
                    label: row.label,
                    role: row.role,
                    ip: row.ip,
                    target: row.target,
                    flows: row.flows,
                    confidence: row.confidence,
                    first_ts: row.first_ts,
                    last_ts: row.last_ts,
                    dst_ports: row.dst_ports,
                    peers: row.peers,
                    status: row.status,
                    attackers: Hosts::new(row.src_ips, row.src_total, attacker, attackers_min),
                    targets: Hosts::new(row.dst_ips, row.dst_total, target, targets_min),
                },
                flow_ids: row.flow_ids,
            }
        })
        .collect())
}
