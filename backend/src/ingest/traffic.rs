//! `traffic.flows.jsonl`: todo el tráfico, y sus resúmenes por minuto y por hora.
//!
//! Los resúmenes se suman al guardar cada flujo, en la misma transacción, así que
//! siempre cuadran con los flujos y ninguno cuenta dos veces.

use std::collections::{HashMap, HashSet};
use std::net::IpAddr;

use chrono::{DateTime, DurationRound, TimeDelta, Utc};
use serde::Deserialize;
use sqlx::PgConnection;
use sqlx::types::ipnet::IpNet;
use uuid::Uuid;

use super::devices::{self, Sighting};
use super::{ContractFile, column};
use crate::config::is_device;
use crate::retention;

/// nfstream corta los flujos a los 120 s. Uno que dice durar más que esto tiene
/// mal las horas, y no se reparte entre miles de minutos.
const MAX_DURATION: TimeDelta = TimeDelta::hours(1);

pub struct Traffic;

#[derive(Deserialize)]
pub struct TrafficLine {
    flow_id: Uuid,
    first_ts: DateTime<Utc>,
    last_ts: DateTime<Utc>,
    src_ip: IpAddr,
    src_port: i32,
    src_mac: String,
    dst_ip: IpAddr,
    dst_port: i32,
    dst_mac: String,
    protocol: i16,
    ip_version: i16,
    src2dst_bytes: i64,
    dst2src_bytes: i64,
    src2dst_packets: i64,
    dst2src_packets: i64,
    in_scope: bool,
    expiration: String,
}

impl ContractFile for Traffic {
    const NAME: &'static str = "traffic.flows.jsonl";
    const SCHEMA: &'static str = include_str!("../../../contract/v1/traffic_flow.schema.json");
    const MAX_AGE: Option<TimeDelta> = Some(retention::RAW);
    type Line = TrafficLine;

    fn ts(line: &TrafficLine) -> DateTime<Utc> {
        line.last_ts
    }

    async fn insert(
        connection: &mut PgConnection,
        lan: IpNet,
        lines: &[TrafficLine],
    ) -> sqlx::Result<Vec<Uuid>> {
        let new = sqlx::query_scalar!(
            "INSERT INTO traffic_flow (flow_id, first_ts, last_ts, src_ip, src_port, src_mac,
                                       dst_ip, dst_port, dst_mac, protocol, ip_version,
                                       src2dst_bytes, dst2src_bytes, src2dst_packets,
                                       dst2src_packets, in_scope, expiration)
             SELECT * FROM unnest($1::uuid[], $2::timestamptz[], $3::timestamptz[], $4::inet[],
                                  $5::int[], $6::text[]::macaddr[], $7::inet[], $8::int[],
                                  $9::text[]::macaddr[], $10::smallint[], $11::smallint[],
                                  $12::bigint[], $13::bigint[], $14::bigint[], $15::bigint[],
                                  $16::bool[], $17::text[])
             ON CONFLICT DO NOTHING
             RETURNING flow_id",
            &column(lines, |line| line.flow_id),
            &column(lines, |line| line.first_ts),
            &column(lines, |line| line.last_ts),
            &column(lines, |line| line.src_ip) as _,
            &column(lines, |line| line.src_port),
            &column(lines, |line| line.src_mac.clone()),
            &column(lines, |line| line.dst_ip) as _,
            &column(lines, |line| line.dst_port),
            &column(lines, |line| line.dst_mac.clone()),
            &column(lines, |line| line.protocol),
            &column(lines, |line| line.ip_version),
            &column(lines, |line| line.src2dst_bytes),
            &column(lines, |line| line.dst2src_bytes),
            &column(lines, |line| line.src2dst_packets),
            &column(lines, |line| line.dst2src_packets),
            &column(lines, |line| line.in_scope),
            &column(lines, |line| line.expiration.clone()),
        )
        .fetch_all(&mut *connection)
        .await?;

        let mut new: HashSet<Uuid> = new.into_iter().collect();
        // `remove`: si un flujo viene dos veces en el lote, cuenta una.
        let new: Vec<_> = lines
            .iter()
            .filter(|line| new.remove(&line.flow_id))
            .collect();
        let counted: Vec<_> = new.iter().copied().filter(|line| line.in_scope).collect();
        add_to_summaries(connection, &summarize(&counted)).await?;
        devices::record(connection, &sightings(lan, &new)).await?;
        add_to_devices(connection, lan, &counted).await?;
        Ok(Vec::new())
    }
}

#[derive(PartialEq, Eq, Hash)]
struct Key<'a> {
    step: &'static str,
    ts: DateTime<Utc>,
    src_ip: IpAddr,
    dst_ip: IpAddr,
    src_mac: &'a str,
    dst_mac: &'a str,
}

#[derive(Default)]
struct Sums {
    src2dst_bytes: i64,
    dst2src_bytes: i64,
    src2dst_packets: i64,
    dst2src_packets: i64,
    flows: i64,
    duration_ms: i64,
}

fn summarize<'a>(lines: &[&'a TrafficLine]) -> Vec<(Key<'a>, Sums)> {
    let mut summaries: HashMap<Key<'a>, Sums> = HashMap::new();
    for line in lines {
        for (index, slice) in split(line.first_ts, line.last_ts).iter().enumerate() {
            let hour = slice.minute.duration_trunc(TimeDelta::hours(1));
            let hour = hour.expect("una hora del contrato se puede redondear");
            for (step, ts) in [("minute", slice.minute), ("hour", hour)] {
                let key = Key {
                    step,
                    ts,
                    src_ip: line.src_ip,
                    dst_ip: line.dst_ip,
                    src_mac: &line.src_mac,
                    dst_mac: &line.dst_mac,
                };
                let sums = summaries.entry(key).or_default();
                sums.src2dst_bytes += slice.share(line.src2dst_bytes);
                sums.dst2src_bytes += slice.share(line.dst2src_bytes);
                sums.src2dst_packets += slice.share(line.src2dst_packets);
                sums.dst2src_packets += slice.share(line.dst2src_packets);
                sums.flows += i64::from(index == 0);
                sums.duration_ms += slice.end - slice.start;
            }
        }
    }
    summaries.into_iter().collect()
}

/// Los dispositivos que delata cada flujo. Quien no contesta puede no existir: es
/// lo que dejan un escaneo o un broadcast.
fn sightings<'a>(lan: IpNet, lines: &[&'a TrafficLine]) -> Vec<Sighting<'a>> {
    let mut sightings = Vec::new();
    for line in lines {
        for (mac, ip, sent) in [
            (&line.src_mac, line.src_ip, line.src2dst_packets),
            (&line.dst_mac, line.dst_ip, line.dst2src_packets),
        ] {
            if sent > 0 && is_device(lan, ip) {
                sightings.push(Sighting {
                    mac,
                    ip,
                    from: line.first_ts.min(line.last_ts),
                    until: line.last_ts,
                    hostname: None,
                });
            }
        }
    }
    sightings
}

/// Suma los bytes a los dispositivos que ya están en el inventario.
async fn add_to_devices(
    connection: &mut PgConnection,
    lan: IpNet,
    lines: &[&TrafficLine],
) -> sqlx::Result<()> {
    let mut totals: HashMap<&str, (i64, i64)> = HashMap::new();
    for line in lines {
        let (sent, received) = (line.src2dst_bytes, line.dst2src_bytes);
        for (mac, ip, up, down) in [
            (&line.src_mac, line.src_ip, sent, received),
            (&line.dst_mac, line.dst_ip, received, sent),
        ] {
            if is_device(lan, ip) {
                let total = totals.entry(mac).or_default();
                total.0 += up;
                total.1 += down;
            }
        }
    }
    let totals: Vec<_> = totals.into_iter().collect();
    sqlx::query!(
        "UPDATE device d SET up_bytes = d.up_bytes + t.up, down_bytes = d.down_bytes + t.down
         FROM unnest($1::text[]::macaddr[], $2::bigint[], $3::bigint[]) AS t(mac, up, down)
         WHERE d.mac = t.mac",
        &column(&totals, |(mac, _)| mac.to_string()),
        &column(&totals, |(_, (up, _))| *up),
        &column(&totals, |(_, (_, down))| *down),
    )
    .execute(connection)
    .await?;
    Ok(())
}

async fn add_to_summaries(
    connection: &mut PgConnection,
    summaries: &[(Key<'_>, Sums)],
) -> sqlx::Result<()> {
    sqlx::query!(
        "INSERT INTO traffic_summary AS s (step, ts, src_ip, dst_ip, src2dst_bytes, dst2src_bytes,
                                           src2dst_packets, dst2src_packets, flows, duration_ms,
                                           src_mac, dst_mac)
         SELECT * FROM unnest($1::text[], $2::timestamptz[], $3::inet[], $4::inet[], $5::bigint[],
                              $6::bigint[], $7::bigint[], $8::bigint[], $9::bigint[], $10::bigint[],
                              $11::text[]::macaddr[], $12::text[]::macaddr[])
         ON CONFLICT (step, ts, src_ip, dst_ip, src_mac, dst_mac) DO UPDATE SET
            src2dst_bytes = s.src2dst_bytes + excluded.src2dst_bytes,
            dst2src_bytes = s.dst2src_bytes + excluded.dst2src_bytes,
            src2dst_packets = s.src2dst_packets + excluded.src2dst_packets,
            dst2src_packets = s.dst2src_packets + excluded.dst2src_packets,
            flows = s.flows + excluded.flows,
            duration_ms = s.duration_ms + excluded.duration_ms",
        &column(summaries, |(key, _)| key.step.to_owned()),
        &column(summaries, |(key, _)| key.ts),
        &column(summaries, |(key, _)| key.src_ip) as _,
        &column(summaries, |(key, _)| key.dst_ip) as _,
        &column(summaries, |(_, sums)| sums.src2dst_bytes),
        &column(summaries, |(_, sums)| sums.dst2src_bytes),
        &column(summaries, |(_, sums)| sums.src2dst_packets),
        &column(summaries, |(_, sums)| sums.dst2src_packets),
        &column(summaries, |(_, sums)| sums.flows),
        &column(summaries, |(_, sums)| sums.duration_ms),
        &column(summaries, |(key, _)| key.src_mac.to_owned()),
        &column(summaries, |(key, _)| key.dst_mac.to_owned()),
    )
    .execute(connection)
    .await?;
    Ok(())
}

/// La parte de un flujo que cae en un minuto, en milisegundos desde su comienzo.
#[derive(Debug, PartialEq)]
struct Slice {
    minute: DateTime<Utc>,
    start: i64,
    end: i64,
    total: i64,
}

impl Slice {
    /// Lo que toca a este trozo de una cantidad del flujo. Redondea lo acumulado,
    /// no cada trozo: así las partes suman justo el total.
    fn share(&self, amount: i64) -> i64 {
        if self.total == 0 {
            return amount;
        }
        let until = |ms: i64| i128::from(amount) * i128::from(ms) / i128::from(self.total);
        (until(self.end) - until(self.start)) as i64
    }
}

fn split(first: DateTime<Utc>, last: DateTime<Utc>) -> Vec<Slice> {
    const MINUTE_MS: i64 = 60_000;
    let (first_ms, last_ms) = (first.timestamp_millis(), last.timestamp_millis());
    let minute = |number: i64| {
        DateTime::from_timestamp_millis(number * MINUTE_MS).expect("sale de una hora válida")
    };
    let total = last_ms - first_ms;
    if total <= 0 || total > MAX_DURATION.num_milliseconds() {
        return vec![Slice {
            minute: minute(last_ms.div_euclid(MINUTE_MS)),
            start: 0,
            end: 0,
            total: 0,
        }];
    }
    // `last_ms - 1`: acabar en punto no llega a ocupar el minuto siguiente.
    (first_ms.div_euclid(MINUTE_MS)..=(last_ms - 1).div_euclid(MINUTE_MS))
        .map(|number| Slice {
            minute: minute(number),
            start: (number * MINUTE_MS - first_ms).max(0),
            end: ((number + 1) * MINUTE_MS - first_ms).min(total),
            total,
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn shares(first: &str, last: &str, amount: i64) -> Vec<(String, i64)> {
        let at = |time| format!("2026-12-03T{time}Z").parse().unwrap();
        split(at(first), at(last))
            .iter()
            .map(|slice| {
                (
                    slice.minute.format("%H:%M").to_string(),
                    slice.share(amount),
                )
            })
            .collect()
    }

    fn expected(parts: &[(&str, i64)]) -> Vec<(String, i64)> {
        parts.iter().map(|(m, n)| (m.to_string(), *n)).collect()
    }

    #[test]
    fn the_example_of_the_guide() {
        assert_eq!(
            shares("12:00:30.000", "12:02:00.000", 900),
            expected(&[("12:00", 300), ("12:01", 600)])
        );
    }

    #[test]
    fn an_instant_goes_to_its_minute() {
        assert_eq!(
            shares("12:00:30.000", "12:00:30.000", 7),
            expected(&[("12:00", 7)])
        );
    }

    #[test]
    fn rounding_loses_nothing() {
        for amount in [0, 1, 2, 1000, i64::MAX] {
            let parts = shares("12:00:13.370", "12:02:11.001", amount);
            assert_eq!(parts.len(), 3);
            assert_eq!(parts.iter().map(|(_, n)| n).sum::<i64>(), amount);
        }
    }

    #[test]
    fn impossible_durations_are_not_shared_out() {
        for first in ["00:00:00.000", "12:05:00.000"] {
            assert_eq!(shares(first, "12:00:30.000", 7), expected(&[("12:00", 7)]));
        }
    }
}
