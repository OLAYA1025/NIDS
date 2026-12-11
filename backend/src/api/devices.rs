//! `/devices`: el inventario de la red y lo que hace cada dispositivo.

use std::net::IpAddr;
use std::sync::Arc;

use axum::Json;
use axum::extract::State;
use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};
use sqlx::PgPool;
use sqlx::types::ipnet::IpNet;
use utoipa::ToSchema;

use super::alerts::{self, Alert, AlertFilter};
use super::error::{ApiError, ErrorBody};
use super::params::{Page, PageRequest, Path, Query, RangeFilter, check_range};
use super::traffic::{self, Conversation, Range, Series, SeriesFilter};
use crate::enrichment::Enrichment;

/// Una MAC bien escrita, en minúsculas y con dos puntos.
#[derive(Deserialize)]
#[serde(try_from = "String")]
pub struct Mac(String);

impl Mac {
    pub fn as_str(&self) -> &str {
        &self.0
    }
}

impl TryFrom<String> for Mac {
    type Error = &'static str;

    fn try_from(text: String) -> Result<Self, Self::Error> {
        let mac = text.to_ascii_lowercase().replace('-', ":");
        let is_byte = |part: &str| part.len() == 2 && part.bytes().all(|b| b.is_ascii_hexdigit());
        if mac.split(':').count() == 6 && mac.split(':').all(is_byte) {
            Ok(Self(mac))
        } else {
            Err("la MAC debe tener la forma 00:11:22:33:44:55")
        }
    }
}

#[derive(Serialize, ToSchema)]
pub struct Device {
    mac: String,
    /// La de la última vez que se vio.
    #[schema(value_type = String)]
    ip: IpAddr,
    /// El nombre que anuncia. Lo elige el propio dispositivo: no es de fiar.
    #[schema(required = true)]
    hostname: Option<String>,
    /// `null` si no se conoce.
    #[schema(required = true)]
    vendor: Option<String>,
    /// MAC inventada por el dispositivo, normalmente por privacidad. No tiene
    /// fabricante y puede cambiar, así que un mismo equipo puede salir dos veces.
    random_mac: bool,
    #[serde(serialize_with = "super::time::millis")]
    first_seen: DateTime<Utc>,
    #[serde(serialize_with = "super::time::millis")]
    last_seen: DateTime<Utc>,
    /// Lo que ha enviado desde que se vio por primera vez.
    up_bytes: i64,
    /// Lo que ha recibido desde que se vio por primera vez.
    down_bytes: i64,
    total_bytes: i64,
}

#[derive(Serialize, ToSchema)]
pub struct DeviceDetail {
    #[serde(flatten)]
    device: Device,
    /// Las IPs que ha tenido, de la más reciente a la más antigua.
    addresses: Vec<Address>,
}

#[derive(Serialize, ToSchema)]
pub struct Address {
    #[schema(value_type = String)]
    ip: IpAddr,
    #[serde(serialize_with = "super::time::millis")]
    since: DateTime<Utc>,
    /// Cuándo pasó a otro dispositivo; `null` si nadie más la ha usado después.
    #[serde(serialize_with = "super::time::option")]
    #[schema(required = true)]
    until: Option<DateTime<Utc>>,
}

/// Inventario, del último visto al que hace más que no se ve
///
/// Sin `from` ni `to`, todos. Con ellos, los que se vieron por última vez desde
/// `from` y por primera vez antes de `to`. El router no sale.
#[utoipa::path(
    get,
    path = "/devices",
    operation_id = "list_devices",
    tag = "dispositivos",
    params(RangeFilter),
    responses((status = 200, body = Page<Device>), (status = 400, body = ErrorBody))
)]
pub async fn list(
    State(pool): State<PgPool>,
    State(enrichment): State<Arc<Enrichment>>,
    Query(filter): Query<RangeFilter>,
) -> Result<Json<Page<Device>>, ApiError> {
    let page = PageRequest::new(filter.page, filter.page_size)?;
    check_range(filter.from, filter.to)?;
    let total = sqlx::query_scalar!(
        r#"SELECT count(*) AS "total!" FROM device
           WHERE ($1::timestamptz IS NULL OR last_seen >= $1)
             AND ($2::timestamptz IS NULL OR first_seen < $2)"#,
        filter.from,
        filter.to
    )
    .fetch_one(&pool)
    .await?;
    let items = fetch(&pool, &enrichment, None, &filter, page).await?;
    Ok(Json(page.of(items, total)))
}

/// Un dispositivo y las IPs que ha tenido
#[utoipa::path(
    get,
    path = "/devices/{mac}",
    operation_id = "get_device",
    tag = "dispositivos",
    params(("mac" = String, Path, description = "MAC del dispositivo")),
    responses(
        (status = 200, body = DeviceDetail),
        (status = 400, body = ErrorBody),
        (status = 404, body = ErrorBody)
    )
)]
pub async fn detail(
    State(pool): State<PgPool>,
    State(enrichment): State<Arc<Enrichment>>,
    Path(mac): Path<Mac>,
) -> Result<Json<DeviceDetail>, ApiError> {
    let page = PageRequest::new(None, None)?;
    let all = RangeFilter::default();
    let found = fetch(&pool, &enrichment, Some(&mac), &all, page).await?;
    let device = found.into_iter().next().ok_or(ApiError::NotFound)?;
    let addresses = sqlx::query_as!(
        Address,
        r#"SELECT ip AS "ip!: IpAddr", since AS "since!", until FROM device_address
           WHERE mac = $1::text::macaddr ORDER BY since DESC, ip"#,
        mac.as_str()
    )
    .fetch_all(&pool)
    .await?;
    Ok(Json(DeviceDetail { device, addresses }))
}

async fn fetch(
    pool: &PgPool,
    enrichment: &Enrichment,
    mac: Option<&Mac>,
    filter: &RangeFilter,
    page: PageRequest,
) -> sqlx::Result<Vec<Device>> {
    // El segundo bit del primer byte marca una MAC que no puso el fabricante.
    let mut devices = sqlx::query_as!(
        Device,
        r#"SELECT mac::text AS "mac!", ip AS "ip: IpAddr", hostname, NULL::text AS vendor,
                  mac & '02:00:00:00:00:00'::macaddr <> '00:00:00:00:00:00'::macaddr
                      AS "random_mac!",
                  first_seen, last_seen, up_bytes, down_bytes,
                  up_bytes + down_bytes AS "total_bytes!"
           FROM device
           WHERE ($1::text IS NULL OR mac = $1::text::macaddr)
             AND ($2::timestamptz IS NULL OR last_seen >= $2)
             AND ($3::timestamptz IS NULL OR first_seen < $3)
           ORDER BY last_seen DESC, device.mac
           LIMIT $4 OFFSET $5"#,
        mac.map(Mac::as_str),
        filter.from,
        filter.to,
        page.limit(),
        page.offset()
    )
    .fetch_all(pool)
    .await?;
    for device in devices.iter_mut().filter(|device| !device.random_mac) {
        device.vendor = enrichment.vendor(&device.mac).map(str::to_owned);
    }
    Ok(devices)
}

async fn check_exists(pool: &PgPool, mac: &Mac) -> Result<(), ApiError> {
    let exists = sqlx::query_scalar!(
        r#"SELECT EXISTS (SELECT 1 FROM device WHERE mac = $1::text::macaddr) AS "exists!""#,
        mac.as_str()
    )
    .fetch_one(pool)
    .await?;
    if exists {
        Ok(())
    } else {
        Err(ApiError::NotFound)
    }
}

/// Como `/traffic/series`, visto desde un dispositivo: sube lo que él envía
#[utoipa::path(
    get,
    path = "/devices/{mac}/traffic",
    operation_id = "get_device_traffic",
    tag = "dispositivos",
    params(("mac" = String, Path, description = "MAC del dispositivo"), SeriesFilter),
    responses(
        (status = 200, body = Series),
        (status = 400, body = ErrorBody),
        (status = 404, body = ErrorBody)
    )
)]
pub async fn device_traffic(
    State(pool): State<PgPool>,
    State(lan): State<IpNet>,
    Path(mac): Path<Mac>,
    Query(filter): Query<SeriesFilter>,
) -> Result<Json<Series>, ApiError> {
    check_exists(&pool, &mac).await?;
    let series = traffic::series_of(&pool, lan, &filter, Some(&mac)).await;
    series.map(Json)
}

/// Como `/traffic/top-conversations`, solo las de un dispositivo
#[utoipa::path(
    get,
    path = "/devices/{mac}/conversations",
    operation_id = "list_device_conversations",
    tag = "dispositivos",
    params(("mac" = String, Path, description = "MAC del dispositivo"), RangeFilter),
    responses(
        (status = 200, body = Page<Conversation>),
        (status = 400, body = ErrorBody),
        (status = 404, body = ErrorBody)
    )
)]
pub async fn conversations(
    State(pool): State<PgPool>,
    State(lan): State<IpNet>,
    Path(mac): Path<Mac>,
    Query(filter): Query<RangeFilter>,
) -> Result<Json<Page<Conversation>>, ApiError> {
    check_exists(&pool, &mac).await?;
    let found = traffic::conversations_of(&pool, lan, &filter, Some(&mac)).await;
    found.map(Json)
}

#[derive(Serialize, ToSchema)]
pub struct DeviceDomain {
    domain: String,
    /// Veces que lo ha preguntado, de cualquier tipo (`A`, `AAAA`, `HTTPS`...).
    queries: i64,
    /// Última consulta.
    #[serde(serialize_with = "super::time::millis")]
    last_ts: DateTime<Utc>,
}

/// Dominios que más consulta un dispositivo
///
/// Sin `from` ni `to`, las últimas 24 horas. Solo se conservan 7 días, y las
/// consultas por DNS cifrado no se ven.
#[utoipa::path(
    get,
    path = "/devices/{mac}/domains",
    operation_id = "list_device_domains",
    tag = "dispositivos",
    params(("mac" = String, Path, description = "MAC del dispositivo"), RangeFilter),
    responses(
        (status = 200, body = Page<DeviceDomain>),
        (status = 400, body = ErrorBody),
        (status = 404, body = ErrorBody)
    )
)]
pub async fn domains(
    State(pool): State<PgPool>,
    Path(mac): Path<Mac>,
    Query(filter): Query<RangeFilter>,
) -> Result<Json<Page<DeviceDomain>>, ApiError> {
    let page = PageRequest::new(filter.page, filter.page_size)?;
    let range = Range::new(filter.from, filter.to, None)?;
    check_exists(&pool, &mac).await?;
    let total = sqlx::query_scalar!(
        r#"SELECT count(DISTINCT lower(q.qname)) AS "total!"
           FROM dns_query q JOIN device_address a ON a.ip = q.client_ip
                AND q.ts >= a.since AND (a.until IS NULL OR q.ts < a.until)
           WHERE a.mac = $1::text::macaddr AND q.ts >= $2 AND q.ts < $3"#,
        mac.as_str(),
        range.from,
        range.to
    )
    .fetch_one(&pool)
    .await?;
    let items = sqlx::query_as!(
        DeviceDomain,
        r#"SELECT lower(q.qname) AS "domain!", count(*) AS "queries!", max(q.ts) AS "last_ts!"
           FROM dns_query q JOIN device_address a ON a.ip = q.client_ip
                AND q.ts >= a.since AND (a.until IS NULL OR q.ts < a.until)
           WHERE a.mac = $1::text::macaddr AND q.ts >= $2 AND q.ts < $3
           GROUP BY lower(q.qname)
           ORDER BY count(*) DESC, lower(q.qname)
           LIMIT $4 OFFSET $5"#,
        mac.as_str(),
        range.from,
        range.to,
        page.limit(),
        page.offset()
    )
    .fetch_all(&pool)
    .await?;
    Ok(Json(page.of(items, total)))
}

/// Como `/alerts`, solo aquellas en las que aparece un dispositivo
///
/// Cuenta como atacante o como objetivo, en la alerta o en cualquiera de sus flujos.
#[utoipa::path(
    get,
    path = "/devices/{mac}/alerts",
    operation_id = "list_device_alerts",
    tag = "dispositivos",
    params(("mac" = String, Path, description = "MAC del dispositivo"), AlertFilter),
    responses(
        (status = 200, body = Page<Alert>),
        (status = 400, body = ErrorBody),
        (status = 404, body = ErrorBody)
    )
)]
pub async fn device_alerts(
    State(pool): State<PgPool>,
    Path(mac): Path<Mac>,
    Query(filter): Query<AlertFilter>,
) -> Result<Json<Page<Alert>>, ApiError> {
    check_exists(&pool, &mac).await?;
    alerts::page_of(&pool, &filter, Some(&mac)).await.map(Json)
}
