//! `/destinations`: con qué países, redes y dominios habla la red.

use std::collections::HashMap;
use std::hash::Hash;
use std::net::IpAddr;
use std::sync::Arc;

use axum::Json;
use axum::extract::State;
use chrono::{DateTime, Utc};
use serde::Serialize;
use sqlx::PgPool;
use sqlx::types::ipnet::IpNet;
use utoipa::ToSchema;

use super::error::{ApiError, ErrorBody};
use super::params::{Page, PageRequest, Query, RangeFilter};
use super::traffic::Range;
use crate::enrichment::Enrichment;

#[derive(Serialize, ToSchema)]
pub struct CountryTraffic {
    /// Código ISO de dos letras; `null` si no se conoce el país.
    #[schema(required = true)]
    code: Option<String>,
    /// En español si la base lo trae; si no, en inglés.
    #[schema(required = true)]
    name: Option<String>,
    /// IPs distintas.
    ips: i64,
    /// Lo que sale de la red hacia ese país.
    up_bytes: i64,
    down_bytes: i64,
    total_bytes: i64,
}

#[derive(Serialize, ToSchema)]
pub struct AsnTraffic {
    /// Número de la red; `null` si no se conoce.
    #[schema(required = true)]
    asn: Option<u32>,
    /// La empresa dueña de la red.
    #[schema(required = true)]
    organization: Option<String>,
    /// IPs distintas.
    ips: i64,
    /// Lo que sale hacia ella.
    up_bytes: i64,
    down_bytes: i64,
    total_bytes: i64,
}

#[derive(Default)]
struct Totals {
    ips: i64,
    up_bytes: i64,
    down_bytes: i64,
}

/// Países de destino, del que mueve más bytes al que menos
///
/// Sin `from` ni `to`, las últimas 24 horas. No cuentan las IPs privadas ni las
/// IPv6 locales. Las de país desconocido van juntas, con `code` a `null`.
#[utoipa::path(
    get,
    path = "/destinations/countries",
    operation_id = "list_destination_countries",
    tag = "destinos",
    params(RangeFilter),
    responses((status = 200, body = Page<CountryTraffic>), (status = 400, body = ErrorBody))
)]
pub async fn countries(
    State(pool): State<PgPool>,
    State(lan): State<IpNet>,
    State(enrichment): State<Arc<Enrichment>>,
    Query(filter): Query<RangeFilter>,
) -> Result<Json<Page<CountryTraffic>>, ApiError> {
    let ranking = rank(&pool, lan, &filter, |ip| enrichment.country(ip)).await?;
    Ok(Json(ranking.map(|(country, totals)| {
        let (code, name) = country.map(|c| (c.code, c.name)).unzip();
        CountryTraffic {
            code,
            name: name.flatten(),
            ips: totals.ips,
            up_bytes: totals.up_bytes,
            down_bytes: totals.down_bytes,
            total_bytes: totals.up_bytes + totals.down_bytes,
        }
    })))
}

/// Redes de destino (ASN), de la que mueve más bytes a la que menos
///
/// Un ASN identifica a la empresa dueña de una red. Sin `from` ni `to`, las últimas
/// 24 horas. Las IPs de red desconocida van juntas, con `asn` a `null`.
#[utoipa::path(
    get,
    path = "/destinations/asns",
    operation_id = "list_destination_asns",
    tag = "destinos",
    params(RangeFilter),
    responses((status = 200, body = Page<AsnTraffic>), (status = 400, body = ErrorBody))
)]
pub async fn asns(
    State(pool): State<PgPool>,
    State(lan): State<IpNet>,
    State(enrichment): State<Arc<Enrichment>>,
    Query(filter): Query<RangeFilter>,
) -> Result<Json<Page<AsnTraffic>>, ApiError> {
    let ranking = rank(&pool, lan, &filter, |ip| enrichment.asn(ip)).await?;
    Ok(Json(ranking.map(|(asn, totals)| {
        let (number, organization) = asn.map(|a| (a.number, a.organization)).unzip();
        AsnTraffic {
            asn: number,
            organization: organization.flatten(),
            ips: totals.ips,
            up_bytes: totals.up_bytes,
            down_bytes: totals.down_bytes,
            total_bytes: totals.up_bytes + totals.down_bytes,
        }
    })))
}

/// Suma el tráfico externo por lo que `group` diga de cada IP.
async fn rank<K: Hash + Ord>(
    pool: &PgPool,
    lan: IpNet,
    filter: &RangeFilter,
    group: impl Fn(IpAddr) -> Option<K>,
) -> Result<Page<(Option<K>, Totals)>, ApiError> {
    let page = PageRequest::new(filter.page, filter.page_size)?;
    let range = Range::new(filter.from, filter.to, None)?;
    // Sube lo que va hacia la IP externa, inicie quien inicie.
    let rows = sqlx::query!(
        r#"SELECT ip AS "ip!: IpAddr", sum(up)::bigint AS "up!", sum(down)::bigint AS "down!"
           FROM traffic_summary CROSS JOIN LATERAL (VALUES
               (src_ip, dst2src_bytes, src2dst_bytes),
               (dst_ip, src2dst_bytes, dst2src_bytes)
           ) AS side(ip, up, down)
           WHERE step = $1 AND ts >= $2 AND ts < $3 AND NOT ip <<= $4
           GROUP BY ip"#,
        range.step as _,
        range.start()?,
        range.to,
        lan as _
    )
    .fetch_all(pool)
    .await?;

    let mut groups: HashMap<Option<K>, Totals> = HashMap::new();
    for row in rows.iter().filter(|row| is_external(row.ip)) {
        let totals = groups.entry(group(row.ip)).or_default();
        totals.ips += 1;
        totals.up_bytes += row.up;
        totals.down_bytes += row.down;
    }
    let mut ranking: Vec<_> = groups.into_iter().collect();
    ranking.sort_by(|(a, x), (b, y)| {
        let (x, y) = (x.up_bytes + x.down_bytes, y.up_bytes + y.down_bytes);
        y.cmp(&x).then_with(|| a.cmp(b))
    });
    Ok(page.cut(ranking))
}

/// Si una IP de fuera de la subred está en Internet, y no en otra red local.
fn is_external(ip: IpAddr) -> bool {
    match ip.to_canonical() {
        IpAddr::V4(ip) => {
            !(ip.is_private()
                || ip.is_loopback()
                || ip.is_link_local()
                || ip.is_multicast()
                || ip.is_broadcast()
                || ip.is_unspecified())
        }
        IpAddr::V6(ip) => {
            !(ip.is_unique_local()
                || ip.is_loopback()
                || ip.is_unicast_link_local()
                || ip.is_multicast()
                || ip.is_unspecified())
        }
    }
}

#[derive(Serialize, ToSchema)]
pub struct DomainQueries {
    domain: String,
    /// Veces que se ha preguntado, de cualquier tipo (`A`, `AAAA`, `HTTPS`...).
    queries: i64,
    /// Dispositivos distintos que lo han preguntado.
    devices: i64,
    /// Última consulta.
    #[serde(serialize_with = "super::time::millis")]
    last_ts: DateTime<Utc>,
}

/// Dominios más consultados en la red
///
/// Sin `from` ni `to`, las últimas 24 horas. Solo se conservan 7 días, y las
/// consultas por DNS cifrado no se ven.
#[utoipa::path(
    get,
    path = "/destinations/domains",
    operation_id = "list_destination_domains",
    tag = "destinos",
    params(RangeFilter),
    responses((status = 200, body = Page<DomainQueries>), (status = 400, body = ErrorBody))
)]
pub async fn domains(
    State(pool): State<PgPool>,
    Query(filter): Query<RangeFilter>,
) -> Result<Json<Page<DomainQueries>>, ApiError> {
    let page = PageRequest::new(filter.page, filter.page_size)?;
    let range = Range::new(filter.from, filter.to, None)?;
    let total = sqlx::query_scalar!(
        r#"SELECT count(DISTINCT lower(qname)) AS "total!" FROM dns_query
           WHERE ts >= $1 AND ts < $2"#,
        range.from,
        range.to
    )
    .fetch_one(&pool)
    .await?;
    // Un dispositivo que cambia de IP cuenta una vez. Si no está en el inventario,
    // se cuenta por su IP.
    let items = sqlx::query_as!(
        DomainQueries,
        r#"SELECT lower(q.qname) AS "domain!", count(*) AS "queries!",
                  count(DISTINCT coalesce(a.mac::text, q.client_ip::text)) AS "devices!",
                  max(q.ts) AS "last_ts!"
           FROM dns_query q LEFT JOIN device_address a ON a.ip = q.client_ip
                AND q.ts >= a.since AND (a.until IS NULL OR q.ts < a.until)
           WHERE q.ts >= $1 AND q.ts < $2
           GROUP BY lower(q.qname)
           ORDER BY count(*) DESC, lower(q.qname)
           LIMIT $3 OFFSET $4"#,
        range.from,
        range.to,
        page.limit(),
        page.offset()
    )
    .fetch_all(&pool)
    .await?;
    Ok(Json(page.of(items, total)))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn local_addresses_are_not_external() {
        for ip in [
            "10.0.0.1",
            "172.16.0.1",
            "192.168.1.1",
            "169.254.1.1",
            "127.0.0.1",
            "224.0.0.251",
            "255.255.255.255",
            "::1",
            "fe80::1",
            "fd12::1",
            "ff02::fb",
            "::ffff:10.0.0.1",
        ] {
            assert!(!is_external(ip.parse().unwrap()), "{ip}");
        }
        for ip in ["8.8.8.8", "172.32.0.1", "2001:4860:4860::8888"] {
            assert!(is_external(ip.parse().unwrap()), "{ip}");
        }
    }
}
