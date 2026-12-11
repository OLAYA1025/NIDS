//! `/traffic` y `/overview`: cuánto tráfico hay, cuándo y de quién.
//!
//! Todo sale de `traffic_summary`. Una IP dentro de la subred es un equipo de la
//! red. Entre dos equipos de la red, sube lo que envía quien inicia la conexión.

use std::collections::HashMap;
use std::net::IpAddr;

use axum::Json;
use axum::extract::State;
use chrono::{DateTime, DurationRound, TimeDelta, Utc};
use serde::{Deserialize, Serialize};
use sqlx::PgPool;
use sqlx::types::ipnet::IpNet;
use utoipa::{IntoParams, ToSchema};

use super::devices::Mac;
use super::error::{ApiError, ErrorBody};
use super::params::{Page, PageRequest, Query, RangeFilter, check_range};
use crate::config::router_ip;
use crate::retention;

/// Rango por defecto, el mismo que el del panel.
const DEFAULT_RANGE: TimeDelta = TimeDelta::hours(24);

/// Hasta aquí se usan los resúmenes por minuto; más allá, los de hora. Deja un
/// margen sobre los 7 días del panel, que se calculan un poco antes de pedirlos.
const MAX_MINUTE_RANGE: TimeDelta = TimeDelta::days(8);

/// Intervalos como mucho en una respuesta: 13 días por minutos, 2 años por horas.
const MAX_INTERVALS: i64 = 20_000;

#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize, sqlx::Type, ToSchema)]
#[serde(rename_all = "snake_case")]
#[sqlx(type_name = "text", rename_all = "snake_case")]
pub enum Step {
    Minute,
    Hour,
}

impl Step {
    fn duration(self) -> TimeDelta {
        match self {
            Self::Minute => TimeDelta::minutes(1),
            Self::Hour => TimeDelta::hours(1),
        }
    }
}

pub struct Range {
    pub from: DateTime<Utc>,
    pub to: DateTime<Utc>,
    pub step: Step,
}

impl Range {
    /// Sin horas, las últimas 24. Sin `step`, el que convenga al rango.
    pub fn new(
        from: Option<DateTime<Utc>>,
        to: Option<DateTime<Utc>>,
        step: Option<Step>,
    ) -> Result<Self, ApiError> {
        let now = Utc::now();
        let to = to.unwrap_or(now);
        let from = match from {
            Some(from) => from,
            None => to
                .checked_sub_signed(DEFAULT_RANGE)
                .ok_or_else(|| ApiError::Invalid("to está fuera de rango".into()))?,
        };
        check_range(Some(from), Some(to))?;
        let step = step.unwrap_or({
            if to - from > MAX_MINUTE_RANGE || now - from > retention::MINUTE_SUMMARIES {
                Step::Hour
            } else {
                Step::Minute
            }
        });
        Ok(Self { from, to, step })
    }

    /// Comienzo del intervalo que contiene `from`: los intervalos van enteros.
    pub fn start(&self) -> Result<DateTime<Utc>, ApiError> {
        self.from
            .duration_trunc(self.step.duration())
            .map_err(|_| ApiError::Invalid("from está fuera de rango".into()))
    }
}

#[derive(Deserialize, IntoParams)]
#[into_params(parameter_in = Query)]
pub struct SeriesFilter {
    /// Desde esta hora (ISO 8601). Sin ella, 24 horas antes de `to`.
    from: Option<DateTime<Utc>>,
    /// Hasta esta hora, sin incluirla (ISO 8601). Sin ella, ahora.
    to: Option<DateTime<Utc>>,
    /// Sin él, `minute` hasta 8 días y `hour` para más.
    step: Option<Step>,
}

#[derive(Serialize, ToSchema)]
pub struct Series {
    step: Step,
    /// Todos los intervalos del rango, también los que no tienen tráfico.
    items: Vec<Interval>,
}

#[derive(Serialize, ToSchema)]
pub struct Interval {
    /// Comienzo del intervalo.
    #[serde(serialize_with = "super::time::millis")]
    ts: DateTime<Utc>,
    up_bytes: i64,
    down_bytes: i64,
    up_packets: i64,
    down_packets: i64,
    /// Su tráfico (subida más bajada, en bytes) supera la media del rango más dos
    /// desviaciones típicas.
    peak: bool,
}

/// Tráfico total por minuto o por hora, con los picos marcados
///
/// No pagina, porque los picos dependen de todo el rango. Como mucho devuelve
/// 20 000 intervalos. Los que el rango corta por la mitad van enteros.
#[utoipa::path(
    get,
    path = "/traffic/series",
    operation_id = "get_traffic_series",
    tag = "tráfico",
    params(SeriesFilter),
    responses((status = 200, body = Series), (status = 400, body = ErrorBody))
)]
pub async fn series(
    State(pool): State<PgPool>,
    State(lan): State<IpNet>,
    Query(filter): Query<SeriesFilter>,
) -> Result<Json<Series>, ApiError> {
    series_of(&pool, lan, &filter, None).await.map(Json)
}

/// La serie de toda la red o, con `mac`, la de un dispositivo.
pub async fn series_of(
    pool: &PgPool,
    lan: IpNet,
    filter: &SeriesFilter,
    mac: Option<&Mac>,
) -> Result<Series, ApiError> {
    let range = Range::new(filter.from, filter.to, filter.step)?;
    let start = range.start()?;
    let step = range.step.duration();
    let intervals = (range.to - start).num_milliseconds() as u64;
    let intervals = intervals.div_ceil(step.num_milliseconds() as u64) as i64;
    if intervals > MAX_INTERVALS {
        return Err(ApiError::Invalid(format!(
            "el rango tiene {intervals} intervalos y el máximo es {MAX_INTERVALS}; \
             usa step=hour o un rango más corto"
        )));
    }

    let rows = sqlx::query!(
        r#"SELECT ts,
                  sum(CASE WHEN inbound THEN dst2src_bytes ELSE src2dst_bytes END)::bigint AS "up_bytes!",
                  sum(CASE WHEN inbound THEN src2dst_bytes ELSE dst2src_bytes END)::bigint AS "down_bytes!",
                  sum(CASE WHEN inbound THEN dst2src_packets ELSE src2dst_packets END)::bigint AS "up_packets!",
                  sum(CASE WHEN inbound THEN src2dst_packets ELSE dst2src_packets END)::bigint AS "down_packets!"
           FROM (SELECT *, CASE WHEN $5::text IS NULL THEN dst_ip <<= $4 AND NOT src_ip <<= $4
                                ELSE NOT (src_ip <<= $4 AND src_mac = $5::text::macaddr)
                           END AS inbound
                 FROM traffic_summary
                 WHERE step = $1 AND ts >= $2 AND ts < $3
                   AND ($5::text IS NULL
                        OR (src_ip <<= $4 AND src_mac = $5::text::macaddr)
                        OR (dst_ip <<= $4 AND dst_mac = $5::text::macaddr))) s
           GROUP BY ts"#,
        range.step as _,
        start,
        range.to,
        lan as _,
        mac.map(Mac::as_str)
    )
    .fetch_all(pool)
    .await?;
    let mut rows: HashMap<_, _> = rows.into_iter().map(|row| (row.ts, row)).collect();

    let mut items: Vec<Interval> = (0..intervals)
        .map(|index| {
            let ts = start + step * index as i32;
            let row = rows.remove(&ts);
            let get = |pick: fn(&_) -> i64| row.as_ref().map_or(0, pick);
            Interval {
                ts,
                up_bytes: get(|row| row.up_bytes),
                down_bytes: get(|row| row.down_bytes),
                up_packets: get(|row| row.up_packets),
                down_packets: get(|row| row.down_packets),
                peak: false,
            }
        })
        .collect();
    let totals: Vec<i64> = items.iter().map(|i| i.up_bytes + i.down_bytes).collect();
    let threshold = peak_threshold(&totals);
    for (item, total) in items.iter_mut().zip(totals) {
        item.peak = total as f64 > threshold;
    }
    Ok(Series {
        step: range.step,
        items,
    })
}

/// La media más dos desviaciones típicas.
fn peak_threshold(values: &[i64]) -> f64 {
    let count = values.len() as f64;
    let mean = values.iter().sum::<i64>() as f64 / count;
    let squares: f64 = values.iter().map(|v| (*v as f64 - mean).powi(2)).sum();
    mean + 2.0 * (squares / count).sqrt()
}

#[derive(Serialize, ToSchema)]
pub struct HostTraffic {
    #[schema(value_type = String)]
    ip: IpAddr,
    /// Lo que ha enviado, a quien sea.
    up_bytes: i64,
    /// Lo que ha recibido.
    down_bytes: i64,
    total_bytes: i64,
    up_packets: i64,
    down_packets: i64,
}

/// Equipos de la red, del que mueve más bytes al que menos
///
/// Sin `from` ni `to`, las últimas 24 horas. El tráfico entre dos equipos de la red
/// cuenta para los dos, así que la suma puede superar al total de `/overview`.
#[utoipa::path(
    get,
    path = "/traffic/top-hosts",
    operation_id = "list_top_hosts",
    tag = "tráfico",
    params(RangeFilter),
    responses((status = 200, body = Page<HostTraffic>), (status = 400, body = ErrorBody))
)]
pub async fn top_hosts(
    State(pool): State<PgPool>,
    State(lan): State<IpNet>,
    Query(filter): Query<RangeFilter>,
) -> Result<Json<Page<HostTraffic>>, ApiError> {
    let page = PageRequest::new(filter.page, filter.page_size)?;
    let range = Range::new(filter.from, filter.to, None)?;
    let start = range.start()?;
    let total = sqlx::query_scalar!(
        r#"SELECT count(DISTINCT ip) AS "total!"
           FROM traffic_summary CROSS JOIN LATERAL (VALUES (src_ip), (dst_ip)) AS side(ip)
           WHERE step = $1 AND ts >= $2 AND ts < $3 AND ip <<= $4"#,
        range.step as _,
        start,
        range.to,
        lan as _
    )
    .fetch_one(&pool)
    .await?;
    let items = sqlx::query_as!(
        HostTraffic,
        r#"SELECT ip AS "ip!: IpAddr",
                  sum(up_bytes)::bigint AS "up_bytes!", sum(down_bytes)::bigint AS "down_bytes!",
                  sum(up_bytes + down_bytes)::bigint AS "total_bytes!",
                  sum(up_packets)::bigint AS "up_packets!",
                  sum(down_packets)::bigint AS "down_packets!"
           FROM traffic_summary CROSS JOIN LATERAL (VALUES
               (src_ip, src2dst_bytes, dst2src_bytes, src2dst_packets, dst2src_packets),
               (dst_ip, dst2src_bytes, src2dst_bytes, dst2src_packets, src2dst_packets)
           ) AS side(ip, up_bytes, down_bytes, up_packets, down_packets)
           WHERE step = $1 AND ts >= $2 AND ts < $3 AND ip <<= $4
           GROUP BY ip
           ORDER BY sum(up_bytes + down_bytes) DESC, ip
           LIMIT $5 OFFSET $6"#,
        range.step as _,
        start,
        range.to,
        lan as _,
        page.limit(),
        page.offset()
    )
    .fetch_all(&pool)
    .await?;
    Ok(Json(page.of(items, total)))
}

#[derive(Serialize, ToSchema)]
pub struct Conversation {
    /// Cliente: quien inicia.
    #[schema(value_type = String)]
    src_ip: IpAddr,
    /// Servidor.
    #[schema(value_type = String)]
    dst_ip: IpAddr,
    /// Bytes del cliente al servidor.
    src2dst_bytes: i64,
    /// Bytes del servidor al cliente.
    dst2src_bytes: i64,
    total_bytes: i64,
    /// Flujos que empiezan en el rango. Una conexión larga llega en trozos de 2 minutos,
    /// y cada uno es un flujo.
    flows: i64,
    /// Suma de lo que duran sus flujos. Si hay varios a la vez, puede superar al rango.
    duration_ms: i64,
}

/// Parejas de cliente y servidor, de la que mueve más bytes a la que menos
///
/// Sin `from` ni `to`, las últimas 24 horas.
#[utoipa::path(
    get,
    path = "/traffic/top-conversations",
    operation_id = "list_top_conversations",
    tag = "tráfico",
    params(RangeFilter),
    responses((status = 200, body = Page<Conversation>), (status = 400, body = ErrorBody))
)]
pub async fn top_conversations(
    State(pool): State<PgPool>,
    State(lan): State<IpNet>,
    Query(filter): Query<RangeFilter>,
) -> Result<Json<Page<Conversation>>, ApiError> {
    conversations_of(&pool, lan, &filter, None).await.map(Json)
}

/// Las de toda la red o, con `mac`, las de un dispositivo.
pub async fn conversations_of(
    pool: &PgPool,
    lan: IpNet,
    filter: &RangeFilter,
    mac: Option<&Mac>,
) -> Result<Page<Conversation>, ApiError> {
    let page = PageRequest::new(filter.page, filter.page_size)?;
    let range = Range::new(filter.from, filter.to, None)?;
    let start = range.start()?;
    let total = sqlx::query_scalar!(
        r#"SELECT count(DISTINCT (src_ip, dst_ip)) AS "total!" FROM traffic_summary
           WHERE step = $1 AND ts >= $2 AND ts < $3
             AND ($5::text IS NULL
                  OR (src_ip <<= $4 AND src_mac = $5::text::macaddr)
                  OR (dst_ip <<= $4 AND dst_mac = $5::text::macaddr))"#,
        range.step as _,
        start,
        range.to,
        lan as _,
        mac.map(Mac::as_str)
    )
    .fetch_one(pool)
    .await?;
    let items = sqlx::query_as!(
        Conversation,
        r#"SELECT src_ip AS "src_ip: IpAddr", dst_ip AS "dst_ip: IpAddr",
                  sum(src2dst_bytes)::bigint AS "src2dst_bytes!",
                  sum(dst2src_bytes)::bigint AS "dst2src_bytes!",
                  sum(src2dst_bytes + dst2src_bytes)::bigint AS "total_bytes!",
                  sum(flows)::bigint AS "flows!", sum(duration_ms)::bigint AS "duration_ms!"
           FROM traffic_summary
           WHERE step = $1 AND ts >= $2 AND ts < $3
             AND ($5::text IS NULL
                  OR (src_ip <<= $4 AND src_mac = $5::text::macaddr)
                  OR (dst_ip <<= $4 AND dst_mac = $5::text::macaddr))
           GROUP BY src_ip, dst_ip
           ORDER BY sum(src2dst_bytes + dst2src_bytes) DESC, src_ip, dst_ip
           LIMIT $6 OFFSET $7"#,
        range.step as _,
        start,
        range.to,
        lan as _,
        mac.map(Mac::as_str),
        page.limit(),
        page.offset()
    )
    .fetch_all(pool)
    .await?;
    Ok(page.of(items, total))
}

#[derive(Deserialize, IntoParams)]
#[into_params(parameter_in = Query)]
pub struct OverviewFilter {
    /// Desde esta hora (ISO 8601). Sin ella, 24 horas antes de `to`.
    from: Option<DateTime<Utc>>,
    /// Hasta esta hora, sin incluirla (ISO 8601). Sin ella, ahora.
    to: Option<DateTime<Utc>>,
}

#[derive(Serialize, ToSchema)]
pub struct Overview {
    #[serde(serialize_with = "super::time::millis")]
    from: DateTime<Utc>,
    #[serde(serialize_with = "super::time::millis")]
    to: DateTime<Utc>,
    /// Alertas sin mirar, sean de cuando sean.
    new_alerts: i64,
    /// Alertas del rango, sin las falsas alarmas.
    attacks: i64,
    traffic: TotalTraffic,
    /// Equipos de la red, sin el router, que han enviado algo en el rango.
    active_devices: i64,
}

#[derive(Serialize, ToSchema)]
pub struct TotalTraffic {
    up_bytes: i64,
    down_bytes: i64,
    total_bytes: i64,
}

/// Las cifras del Resumen
#[utoipa::path(
    get,
    path = "/overview",
    operation_id = "get_overview",
    tag = "tráfico",
    params(OverviewFilter),
    responses((status = 200, body = Overview), (status = 400, body = ErrorBody))
)]
pub async fn overview(
    State(pool): State<PgPool>,
    State(lan): State<IpNet>,
    Query(filter): Query<OverviewFilter>,
) -> Result<Json<Overview>, ApiError> {
    let range = Range::new(filter.from, filter.to, None)?;
    let alerts = sqlx::query!(
        r#"SELECT count(*) FILTER (WHERE status = 'nueva') AS "new!",
                  count(*) FILTER (WHERE status <> 'falsa_alarma' AND ts >= $1 AND ts < $2) AS "attacks!"
           FROM alert"#,
        range.from,
        range.to
    )
    .fetch_one(&pool)
    .await?;
    // Una IP que solo recibe puede no existir: es lo que deja un escaneo de puertos.
    let traffic = sqlx::query!(
        r#"WITH s AS (
               SELECT *, dst_ip <<= $4 AND NOT src_ip <<= $4 AS inbound
               FROM traffic_summary WHERE step = $1 AND ts >= $2 AND ts < $3
           )
           SELECT coalesce(sum(CASE WHEN inbound THEN dst2src_bytes ELSE src2dst_bytes END), 0)::bigint AS "up!",
                  coalesce(sum(CASE WHEN inbound THEN src2dst_bytes ELSE dst2src_bytes END), 0)::bigint AS "down!",
                  (SELECT count(DISTINCT ip)
                   FROM s CROSS JOIN LATERAL (VALUES (src_ip, src2dst_packets), (dst_ip, dst2src_packets))
                       AS side(ip, sent)
                   WHERE sent > 0 AND ip <<= $4 AND ip <> $5) AS "active_devices!"
           FROM s"#,
        range.step as _,
        range.start()?,
        range.to,
        lan as _,
        router_ip(lan) as _
    )
    .fetch_one(&pool)
    .await?;
    Ok(Json(Overview {
        from: range.from,
        to: range.to,
        new_alerts: alerts.new,
        attacks: alerts.attacks,
        traffic: TotalTraffic {
            up_bytes: traffic.up,
            down_bytes: traffic.down,
            total_bytes: traffic.up + traffic.down,
        },
        active_devices: traffic.active_devices,
    }))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn peaks(values: &[i64]) -> Vec<usize> {
        let threshold = peak_threshold(values);
        let is_peak = |index: &usize| values[*index] as f64 > threshold;
        (0..values.len()).filter(is_peak).collect()
    }

    #[test]
    fn a_peak_is_above_the_mean_plus_two_deviations() {
        // Media 5 y desviación típica 2: el umbral es 9, y hay que superarlo.
        assert_eq!(peak_threshold(&[2, 4, 4, 4, 5, 5, 7, 9]), 9.0);
        assert!(peaks(&[2, 4, 4, 4, 5, 5, 7, 9]).is_empty());
        assert_eq!(peaks(&[1, 1, 1, 1, 1, 1, 1, 1, 1, 50]), [9]);
    }

    #[test]
    fn steady_or_missing_traffic_has_no_peaks() {
        assert!(peaks(&[]).is_empty());
        assert!(peaks(&[0, 0, 0]).is_empty());
        assert!(peaks(&[1_234_567_891; 7]).is_empty());
    }
}
