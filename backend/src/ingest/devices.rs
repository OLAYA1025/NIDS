//! El inventario de dispositivos, que se alimenta de `leases.jsonl` y del tráfico.
//!
//! Los dos ficheros se leen a la vez y en cualquier orden. Por eso todo se guarda
//! por la hora del dato, no por la de llegada, y repetirlo no cambia nada.

use std::collections::BTreeMap;
use std::net::IpAddr;

use chrono::{DateTime, Utc};
use serde::Deserialize;
use sqlx::PgConnection;
use sqlx::types::ipnet::IpNet;
use uuid::Uuid;

use super::{ContractFile, column, optional_short_text};
use crate::config::is_device;

pub struct Leases;

#[derive(Deserialize)]
pub struct LeaseLine {
    ts: DateTime<Utc>,
    event: Event,
    mac: String,
    ip: IpAddr,
    #[serde(deserialize_with = "optional_short_text")]
    hostname: Option<String>,
}

#[derive(Deserialize, PartialEq)]
#[serde(rename_all = "snake_case")]
enum Event {
    Alta,
    Renovacion,
    Baja,
}

impl ContractFile for Leases {
    const NAME: &'static str = "leases.jsonl";
    const SCHEMA: &'static str = include_str!("../../../contract/v1/lease.schema.json");
    type Line = LeaseLine;

    fn ts(line: &LeaseLine) -> DateTime<Utc> {
        line.ts
    }

    async fn insert(
        connection: &mut PgConnection,
        lan: IpNet,
        lines: &[LeaseLine],
    ) -> sqlx::Result<Vec<Uuid>> {
        let sightings: Vec<_> = lines
            .iter()
            // En una baja, el dispositivo ya se había ido.
            .filter(|line| line.event != Event::Baja && is_device(lan, line.ip))
            .map(|line| Sighting {
                mac: &line.mac,
                ip: line.ip,
                from: line.ts,
                until: line.ts,
                hostname: line.hostname.as_deref(),
            })
            .collect();
        record(connection, &sightings).await?;
        Ok(Vec::new())
    }
}

/// Un dispositivo visto con una IP durante un rato.
pub struct Sighting<'a> {
    pub mac: &'a str,
    pub ip: IpAddr,
    pub from: DateTime<Utc>,
    pub until: DateTime<Utc>,
    pub hostname: Option<&'a str>,
}

struct Device<'a> {
    ip: IpAddr,
    hostname: Option<(DateTime<Utc>, &'a str)>,
    first_seen: DateTime<Utc>,
    last_seen: DateTime<Utc>,
}

pub async fn record(connection: &mut PgConnection, sightings: &[Sighting<'_>]) -> sqlx::Result<()> {
    if sightings.is_empty() {
        return Ok(());
    }
    // Ordenados por MAC: dos ficheros a la vez bloquean las filas en el mismo orden.
    let mut devices: BTreeMap<&str, Device> = BTreeMap::new();
    for seen in sightings {
        let hostname = seen.hostname.map(|name| (seen.from, name));
        let device = devices.entry(seen.mac).or_insert(Device {
            ip: seen.ip,
            hostname,
            first_seen: seen.from,
            last_seen: seen.until,
        });
        if seen.until >= device.last_seen {
            device.ip = seen.ip;
            device.last_seen = seen.until;
        }
        device.first_seen = device.first_seen.min(seen.from);
        device.hostname = device.hostname.max(hostname);
    }
    let devices: Vec<_> = devices.into_iter().collect();
    sqlx::query!(
        "INSERT INTO device AS d (mac, ip, hostname, hostname_ts, first_seen, last_seen)
         SELECT * FROM unnest($1::text[]::macaddr[], $2::inet[], $3::text[], $4::timestamptz[],
                              $5::timestamptz[], $6::timestamptz[])
         ON CONFLICT (mac) DO UPDATE SET
            ip = CASE WHEN excluded.last_seen >= d.last_seen THEN excluded.ip ELSE d.ip END,
            hostname = CASE WHEN excluded.hostname_ts >= coalesce(d.hostname_ts, '-infinity')
                THEN excluded.hostname ELSE d.hostname END,
            hostname_ts = greatest(d.hostname_ts, excluded.hostname_ts),
            first_seen = least(d.first_seen, excluded.first_seen),
            last_seen = greatest(d.last_seen, excluded.last_seen)",
        &column(&devices, |(mac, _)| mac.to_string()),
        &column(&devices, |(_, device)| device.ip) as _,
        &column(&devices, |(_, device)| device
            .hostname
            .map(|(_, name)| name.to_owned())) as _,
        &column(&devices, |(_, device)| device.hostname.map(|(ts, _)| ts)) as _,
        &column(&devices, |(_, device)| device.first_seen),
        &column(&devices, |(_, device)| device.last_seen),
    )
    .execute(&mut *connection)
    .await?;

    let mut by_time: Vec<_> = sightings.iter().collect();
    by_time.sort_by_key(|seen| (seen.ip, seen.from));
    // Solo importa cuándo una IP cambia de manos.
    by_time.dedup_by_key(|seen| (seen.ip, seen.mac));
    for seen in by_time {
        assign_ip(connection, seen).await?;
    }
    Ok(())
}

async fn assign_ip(connection: &mut PgConnection, seen: &Sighting<'_>) -> sqlx::Result<()> {
    let changed = sqlx::query!(
        "INSERT INTO device_ip (ip, since, mac)
         SELECT $1, $2, $3::text::macaddr
         WHERE $3::text::macaddr IS DISTINCT FROM (
             SELECT mac FROM device_ip WHERE ip = $1 AND since <= $2 ORDER BY since DESC LIMIT 1)
         ON CONFLICT DO NOTHING",
        seen.ip as _,
        seen.from,
        seen.mac
    )
    .execute(&mut *connection)
    .await?;
    if changed.rows_affected() > 0 {
        // Si el siguiente dueño ya era este, es el mismo periodo, que empezó antes.
        sqlx::query!(
            "DELETE FROM device_ip
             WHERE ip = $1 AND mac = $3::text::macaddr
               AND since = (SELECT min(since) FROM device_ip WHERE ip = $1 AND since > $2)",
            seen.ip as _,
            seen.from,
            seen.mac
        )
        .execute(connection)
        .await?;
    }
    Ok(())
}
