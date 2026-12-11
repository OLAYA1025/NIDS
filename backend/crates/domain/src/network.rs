//! La red del laboratorio: consultas DNS, concesiones DHCP, dispositivos y
//! los datos con los que se enriquecen (país, ASN, fabricante).

use std::collections::BTreeMap;
use std::net::IpAddr;

use chrono::{DateTime, TimeDelta, Utc};

use crate::contract::AttackLabel;
use crate::traffic::{LanSubnet, TrafficFlow};

text_enum! {
    /// Resultado de una consulta DNS.
    DnsResult {
        Respuesta => "respuesta",
        Nxdomain => "nxdomain",
        Nodata => "nodata",
        SinRespuesta => "sin_respuesta",
    }
}

/// Una línea de `dns.jsonl`.
#[derive(Debug, Clone, PartialEq)]
pub struct DnsQuery {
    pub ts: DateTime<Utc>,
    pub client_ip: IpAddr,
    pub qname: String,
    pub qtype: String,
    pub answers: Vec<IpAddr>,
    pub cached: bool,
    pub result: DnsResult,
}

text_enum! {
    /// Tipo de cambio en una concesión DHCP.
    LeaseEvent {
        Alta => "alta",
        Renovacion => "renovacion",
        Baja => "baja",
    }
}

/// Una línea de `leases.jsonl`.
#[derive(Debug, Clone, PartialEq)]
pub struct Lease {
    pub ts: DateTime<Utc>,
    pub event: LeaseEvent,
    pub mac: String,
    pub ip: IpAddr,
    pub hostname: Option<String>,
    pub expires: Option<DateTime<Utc>>,
}

/// Un dispositivo del inventario, identificado por su MAC.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Device {
    pub mac: String,
    /// Última IP conocida (de una concesión o del tráfico).
    pub ip: Option<IpAddr>,
    pub hostname: Option<String>,
    pub first_seen: DateTime<Utc>,
    pub last_seen: DateTime<Utc>,
    /// Bytes enviados y recibidos desde que se ve el dispositivo.
    pub total_bytes: u64,
    /// `true` si tiene una concesión DHCP vigente (la última fue alta o
    /// renovación).
    pub leased: bool,
}

/// Fabricante de la tarjeta de red de un dispositivo.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Vendor {
    Known(String),
    /// MAC inventada por el propio dispositivo (bit "administrada
    /// localmente"): no tiene fabricante.
    Random,
    /// No está en la lista, o no hay lista de fabricantes.
    Unknown,
}

/// Bytes de una MAC `aa:bb:cc:dd:ee:ff`. `None` si no tiene esa forma.
pub fn mac_bytes(mac: &str) -> Option<[u8; 6]> {
    let mut out = [0u8; 6];
    let mut parts = mac.split([':', '-']);
    for byte in &mut out {
        *byte = u8::from_str_radix(parts.next()?, 16).ok()?;
    }
    parts.next().is_none().then_some(out)
}

/// ¿Es una MAC aleatoria? Lo es si el bit `0x02` del primer byte (el de
/// "administrada localmente") está activo.
pub fn is_random_mac(mac: &str) -> bool {
    mac_bytes(mac).is_some_and(|b| b[0] & 0x02 != 0)
}

/// Los 3 primeros bytes (el OUI), que identifican al fabricante.
pub fn oui(mac: &str) -> Option<[u8; 3]> {
    mac_bytes(mac).map(|b| [b[0], b[1], b[2]])
}

/// Lo que aporta un lote de flujos al inventario, por MAC de la LAN.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DeviceActivity {
    pub ip: IpAddr,
    pub first_seen: DateTime<Utc>,
    pub last_seen: DateTime<Utc>,
    pub bytes: u64,
}

/// Agrupa por MAC los extremos de la LAN de unos flujos (solo los que están
/// en alcance). La IP que se queda es la del flujo más reciente.
pub fn device_activity(flows: &[TrafficFlow], lan: &LanSubnet) -> BTreeMap<String, DeviceActivity> {
    let mut out: BTreeMap<String, DeviceActivity> = BTreeMap::new();
    for f in flows.iter().filter(|f| f.in_scope) {
        let bytes = f.src2dst_bytes + f.dst2src_bytes;
        for (ip, mac) in [(f.src_ip, &f.src_mac), (f.dst_ip, &f.dst_mac)] {
            if !lan.contains(ip) {
                continue;
            }
            let entry = out.entry(mac.clone()).or_insert(DeviceActivity {
                ip,
                first_seen: f.first_ts,
                last_seen: f.last_ts,
                bytes: 0,
            });
            entry.bytes += bytes;
            entry.first_seen = entry.first_seen.min(f.first_ts);
            if f.last_ts >= entry.last_seen {
                entry.last_seen = f.last_ts;
                entry.ip = ip;
            }
        }
    }
    out
}

/// País y ASN de una IP externa, de las bases `.mmdb`. `None` = desconocido.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct IpInfo {
    /// Código ISO de dos letras, por ejemplo `ES`.
    pub country: Option<String>,
    pub asn: Option<u32>,
    /// Nombre de la red, por ejemplo `GOOGLE`.
    pub as_org: Option<String>,
}

/// Tráfico hacia un país.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CountryStat {
    pub country: Option<String>,
    pub bytes: u64,
    pub packets: u64,
    pub flows: u64,
    /// IPs distintas.
    pub ips: u64,
}

/// Tráfico hacia una red (ASN).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AsnStat {
    pub asn: Option<u32>,
    pub as_org: Option<String>,
    pub bytes: u64,
    pub packets: u64,
    pub flows: u64,
    pub ips: u64,
}

/// Consultas a un dominio.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DomainStat {
    pub domain: String,
    pub queries: u64,
    /// Dispositivos distintos (por IP) que lo consultaron.
    pub clients: u64,
    pub last_ts: DateTime<Utc>,
}

/// Tarjetas de la página de Resumen.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Overview {
    /// Alertas del rango aún sin revisar.
    pub new_alerts: u64,
    /// Todas las alertas sin revisar, de cualquier fecha (el contador de la
    /// barra de navegación).
    pub pending_alerts: u64,
    /// Ataques (alertas agregadas) del rango.
    pub attacks: u64,
    pub attacks_by_label: Vec<(AttackLabel, u64)>,
    /// Bytes de la red en el rango (subida + bajada, sin multicast).
    pub total_bytes: u64,
    /// MACs con tráfico en el rango.
    pub active_devices: u64,
}

/// Plazos de la tarea de retención (guía del backend, "Retención").
pub mod retention {
    use super::TimeDelta;

    /// `traffic_flow` y `dns_query`.
    pub const RAW: TimeDelta = TimeDelta::days(7);
    /// Resúmenes por minuto.
    pub const MINUTE_SUMMARIES: TimeDelta = TimeDelta::days(30);
    /// Resúmenes por hora.
    pub const HOUR_SUMMARIES: TimeDelta = TimeDelta::days(365);
}

/// Filas borradas por la tarea de retención.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct PurgeReport {
    pub traffic_flows: u64,
    pub dns_queries: u64,
    pub minute_rows: u64,
    pub hour_rows: u64,
    pub sessions: u64,
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::traffic::Expiration;
    use chrono::TimeZone;
    use uuid::Uuid;

    #[test]
    fn random_macs_have_the_locally_administered_bit() {
        assert!(is_random_mac("7a:3f:c2:91:0d:44"));
        assert!(is_random_mac("02:4e:49:44:53:01"));
        assert!(is_random_mac("de:ad:be:ef:00:01"));
        assert!(!is_random_mac("00:16:32:4a:7e:15"));
        assert!(!is_random_mac("cc:eb:5e:18:a2:6f"));
        assert!(!is_random_mac("no es una mac"));
    }

    #[test]
    fn oui_is_the_first_three_bytes() {
        assert_eq!(oui("00:16:32:4a:7e:15"), Some([0x00, 0x16, 0x32]));
        assert_eq!(oui("00-16-32-4A-7E-15"), Some([0x00, 0x16, 0x32]));
        assert_eq!(oui("00:16:32"), None);
        assert_eq!(oui("00:16:32:4a:7e:15:99"), None);
    }

    #[test]
    fn activity_keeps_the_latest_ip_and_sums_bytes() {
        let t = |s| {
            Utc.with_ymd_and_hms(2026, 12, 3, 12, 0, s)
                .single()
                .unwrap_or_default()
        };
        let flow = |ip: [u8; 4], start, bytes| TrafficFlow {
            flow_id: Uuid::nil(),
            first_ts: t(start),
            last_ts: t(start + 1),
            src_ip: ip.into(),
            src_port: 40000,
            src_mac: "00:16:32:4a:7e:15".into(),
            dst_ip: [8, 8, 8, 8].into(),
            dst_port: 53,
            dst_mac: "02:4e:49:44:53:01".into(),
            protocol: 17,
            src2dst_bytes: bytes,
            dst2src_bytes: 0,
            src2dst_packets: 1,
            dst2src_packets: 0,
            in_scope: true,
            expiration: Expiration::Inactividad,
        };
        let a = device_activity(
            &[
                flow([192, 168, 50, 7], 10, 5),
                flow([192, 168, 50, 9], 20, 7),
            ],
            &LanSubnet::default(),
        );
        assert_eq!(a.len(), 1, "la MAC del router (destino externo) no cuenta");
        let d = &a["00:16:32:4a:7e:15"];
        assert_eq!(d.bytes, 12);
        assert_eq!(d.ip, IpAddr::from([192, 168, 50, 9]));
        assert_eq!(d.first_seen, t(10));
        assert_eq!(d.last_seen, t(21));
    }
}
