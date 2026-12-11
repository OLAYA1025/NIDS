//! `dns.jsonl`: los nombres que consulta cada dispositivo.

use std::net::IpAddr;

use chrono::{DateTime, TimeDelta, Utc};
use serde::Deserialize;
use sqlx::PgConnection;
use sqlx::types::ipnet::IpNet;
use uuid::Uuid;

use super::{ContractFile, column, short_text};
use crate::retention;

pub struct DnsQueries;

#[derive(Deserialize)]
pub struct DnsLine {
    ts: DateTime<Utc>,
    client_ip: IpAddr,
    #[serde(deserialize_with = "short_text")]
    qname: String,
    #[serde(deserialize_with = "short_text")]
    qtype: String,
    answers: Vec<IpAddr>,
    cached: bool,
    result: String,
}

impl DnsLine {
    /// Las respuestas como literal de PostgreSQL: `unnest` no admite una lista
    /// dentro de cada fila.
    fn answers_literal(&self) -> String {
        let answers: Vec<_> = self.answers.iter().map(IpAddr::to_string).collect();
        format!("{{{}}}", answers.join(","))
    }
}

impl ContractFile for DnsQueries {
    const NAME: &'static str = "dns.jsonl";
    const SCHEMA: &'static str = include_str!("../../../contract/v1/dns.schema.json");
    const MAX_AGE: Option<TimeDelta> = Some(retention::RAW);
    type Line = DnsLine;

    fn ts(line: &DnsLine) -> DateTime<Utc> {
        line.ts
    }

    async fn insert(
        connection: &mut PgConnection,
        _: IpNet,
        lines: &[DnsLine],
    ) -> sqlx::Result<Vec<Uuid>> {
        sqlx::query!(
            "INSERT INTO dns_query (ts, client_ip, qname, qtype, answers, cached, result)
             SELECT ts, client_ip, qname, qtype, answers::inet[], cached, result
             FROM unnest($1::timestamptz[], $2::inet[], $3::text[], $4::text[], $5::text[],
                         $6::bool[], $7::text[])
                 AS line(ts, client_ip, qname, qtype, answers, cached, result)
             ON CONFLICT DO NOTHING",
            &column(lines, |line| line.ts),
            &column(lines, |line| line.client_ip) as _,
            &column(lines, |line| line.qname.clone()),
            &column(lines, |line| line.qtype.clone()),
            &column(lines, DnsLine::answers_literal),
            &column(lines, |line| line.cached),
            &column(lines, |line| line.result.clone()),
        )
        .execute(connection)
        .await?;
        Ok(Vec::new())
    }
}
