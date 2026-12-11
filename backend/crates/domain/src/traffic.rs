//! Tráfico: los flujos de `traffic.flows.jsonl` y las reglas para
//! resumirlos (reparto por minutos, subida y bajada, picos).
//!
//! Todo aquí son funciones puras, sin base de datos: se prueban con números
//! conocidos.

use std::collections::BTreeMap;
use std::net::IpAddr;
use std::str::FromStr;

use chrono::{DateTime, DurationRound, TimeDelta, Utc};
use uuid::Uuid;

text_enum! {
    /// Por qué terminó un flujo.
    Expiration {
        Inactividad => "inactividad",
        Corte => "corte",
        Fin => "fin",
    }
}

text_enum! {
    /// Tamaño de cada intervalo de una serie o de un resumen.
    Step {
        Minute => "minute",
        Hour => "hour",
    }
}

impl Step {
    pub fn duration(self) -> TimeDelta {
        match self {
            Step::Minute => TimeDelta::minutes(1),
            Step::Hour => TimeDelta::hours(1),
        }
    }

    /// Principio del intervalo que contiene `t`.
    pub fn floor(self, t: DateTime<Utc>) -> DateTime<Utc> {
        t.duration_trunc(self.duration()).unwrap_or(t)
    }

    /// El paso por defecto para un rango: por minuto hasta 7 días (los
    /// resúmenes por minuto se guardan 30 días), por hora si es más largo.
    pub fn for_range(range: TimeDelta) -> Self {
        if range <= TimeDelta::days(7) {
            Step::Minute
        } else {
            Step::Hour
        }
    }
}

/// Un flujo de `traffic.flows.jsonl`. Extremos orientados cliente -> servidor.
#[derive(Debug, Clone, PartialEq)]
pub struct TrafficFlow {
    pub flow_id: Uuid,
    pub first_ts: DateTime<Utc>,
    pub last_ts: DateTime<Utc>,
    pub src_ip: IpAddr,
    pub src_port: u16,
    pub src_mac: String,
    pub dst_ip: IpAddr,
    pub dst_port: u16,
    pub dst_mac: String,
    pub protocol: u8,
    pub src2dst_bytes: u64,
    pub dst2src_bytes: u64,
    pub src2dst_packets: u64,
    pub dst2src_packets: u64,
    /// `false` para multicast y broadcast: no cuentan en los resúmenes.
    pub in_scope: bool,
    pub expiration: Expiration,
}

/// La subred del laboratorio (`NIDS_LAN_SUBNET`), por ejemplo
/// `192.168.50.0/24`. Una IP dentro es un host de la LAN; fuera, un destino
/// externo.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct LanSubnet {
    network: IpAddr,
    prefix: u8,
}

impl LanSubnet {
    pub fn contains(&self, ip: IpAddr) -> bool {
        match (self.network, ip) {
            (IpAddr::V4(net), IpAddr::V4(ip)) => {
                prefix_eq(&net.octets(), &ip.octets(), self.prefix)
            }
            (IpAddr::V6(net), IpAddr::V6(ip)) => {
                prefix_eq(&net.octets(), &ip.octets(), self.prefix)
            }
            _ => false,
        }
    }
}

impl Default for LanSubnet {
    fn default() -> Self {
        Self {
            network: IpAddr::from([192, 168, 50, 0]),
            prefix: 24,
        }
    }
}

impl std::fmt::Display for LanSubnet {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{}/{}", self.network, self.prefix)
    }
}

/// ¿Coinciden los primeros `prefix` bits?
fn prefix_eq(a: &[u8], b: &[u8], prefix: u8) -> bool {
    let full = usize::from(prefix / 8);
    let rest = prefix % 8;
    if a[..full] != b[..full] {
        return false;
    }
    if rest == 0 {
        return true;
    }
    let mask = 0xffu8 << (8 - rest);
    (a[full] & mask) == (b[full] & mask)
}

impl FromStr for LanSubnet {
    type Err = String;

    fn from_str(text: &str) -> Result<Self, String> {
        let bad = || format!("subred no válida: {text:?} (se espera algo como 192.168.50.0/24)");
        let (ip, prefix) = text.trim().split_once('/').ok_or_else(bad)?;
        let network: IpAddr = ip.parse().map_err(|_| bad())?;
        let prefix: u8 = prefix.parse().map_err(|_| bad())?;
        let max = if network.is_ipv4() { 32 } else { 128 };
        if prefix > max {
            return Err(bad());
        }
        Ok(Self { network, prefix })
    }
}

/// Reparte `value` entre los intervalos de `step` que toca un flujo, según
/// el tiempo que pasa en cada uno ("reparto proporcional" de la guía).
///
/// Los trozos son enteros y **suman exactamente `value`**: el trozo `i` es
/// `⌊value · fin_i / D⌋ − ⌊value · inicio_i / D⌋`, con tiempos en
/// milisegundos desde `first`. Si `first == last`, todo va a ese intervalo.
pub fn spread(
    first: DateTime<Utc>,
    last: DateTime<Utc>,
    step: Step,
    value: u64,
) -> Vec<(DateTime<Utc>, u64)> {
    let start_bucket = step.floor(first);
    let total_ms = (last - first).num_milliseconds();
    if total_ms <= 0 {
        return vec![(start_bucket, value)];
    }
    let total = u128::try_from(total_ms).unwrap_or(1);
    let value = u128::from(value);
    let mut parts = Vec::new();
    let mut bucket = start_bucket;
    let mut taken = 0u128;
    while bucket <= last {
        let end = (bucket + step.duration()).min(last);
        let elapsed = u128::try_from((end - first).num_milliseconds().max(0)).unwrap_or(0);
        let upto = value * elapsed / total;
        let part = upto - taken;
        taken = upto;
        if part > 0 || parts.is_empty() {
            parts.push((bucket, u64::try_from(part).unwrap_or(u64::MAX)));
        }
        if end >= last {
            break;
        }
        bucket += step.duration();
    }
    parts
}

/// Bytes y paquetes vistos desde un host: lo que envía (subida) y lo que
/// recibe (bajada).
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Volume {
    pub up_bytes: u64,
    pub down_bytes: u64,
    pub up_packets: u64,
    pub down_packets: u64,
}

impl Volume {
    pub fn bytes(&self) -> u64 {
        self.up_bytes + self.down_bytes
    }

    pub fn packets(&self) -> u64 {
        self.up_packets + self.down_packets
    }
}

impl std::ops::AddAssign for Volume {
    fn add_assign(&mut self, o: Self) {
        self.up_bytes += o.up_bytes;
        self.down_bytes += o.down_bytes;
        self.up_packets += o.up_packets;
        self.down_packets += o.down_packets;
    }
}

impl TrafficFlow {
    /// Volumen visto desde el cliente (`src`): `src2dst` es lo que envía.
    fn client_view(&self) -> Volume {
        Volume {
            up_bytes: self.src2dst_bytes,
            down_bytes: self.dst2src_bytes,
            up_packets: self.src2dst_packets,
            down_packets: self.dst2src_packets,
        }
    }

    /// Volumen visto desde el servidor (`dst`): lo contrario.
    fn server_view(&self) -> Volume {
        Volume {
            up_bytes: self.dst2src_bytes,
            down_bytes: self.src2dst_bytes,
            up_packets: self.dst2src_packets,
            down_packets: self.src2dst_packets,
        }
    }

    /// Subida y bajada de la red del laboratorio: si el cliente es de la
    /// LAN, `src2dst` es subida; si solo lo es el servidor, al revés.
    pub fn lan_volume(&self, lan: &LanSubnet) -> Volume {
        if !lan.contains(self.src_ip) && lan.contains(self.dst_ip) {
            self.server_view()
        } else {
            self.client_view()
        }
    }
}

/// Reparte un volumen entre intervalos (cada cifra por separado, todas con
/// el mismo reparto en el tiempo).
fn spread_volume(f: &TrafficFlow, step: Step, v: Volume) -> Vec<(DateTime<Utc>, Volume)> {
    let mut out: BTreeMap<DateTime<Utc>, Volume> = BTreeMap::new();
    let parts = [
        spread(f.first_ts, f.last_ts, step, v.up_bytes),
        spread(f.first_ts, f.last_ts, step, v.down_bytes),
        spread(f.first_ts, f.last_ts, step, v.up_packets),
        spread(f.first_ts, f.last_ts, step, v.down_packets),
    ];
    for (i, list) in parts.iter().enumerate() {
        for (bucket, n) in list {
            let e = out.entry(*bucket).or_default();
            match i {
                0 => e.up_bytes += n,
                1 => e.down_bytes += n,
                2 => e.up_packets += n,
                _ => e.down_packets += n,
            }
        }
    }
    out.into_iter().collect()
}

/// Fila de resumen del tráfico total.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct TotalRow {
    pub volume: Volume,
    /// Flujos que empiezan en el intervalo.
    pub flows: u64,
}

/// Fila de resumen de un host de la LAN.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct HostRow {
    pub volume: Volume,
    pub flows: u64,
}

/// Fila de resumen de una conversación (cliente -> servidor).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ConversationRow {
    pub bytes: u64,
    pub packets: u64,
    pub flows: u64,
    pub first_ts: DateTime<Utc>,
    pub last_ts: DateTime<Utc>,
}

/// Fila de resumen de un destino externo.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct DestinationRow {
    pub bytes: u64,
    pub packets: u64,
    pub flows: u64,
}

/// Lo que suman unos flujos nuevos a los resúmenes de un `step`. El
/// adaptador de base de datos lo suma a lo que ya había.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct TrafficSummary {
    pub total: BTreeMap<DateTime<Utc>, TotalRow>,
    /// Clave: (intervalo, IP del host, MAC del host).
    pub hosts: BTreeMap<(DateTime<Utc>, IpAddr, String), HostRow>,
    /// Clave: (intervalo, cliente, servidor).
    pub conversations: BTreeMap<(DateTime<Utc>, IpAddr, IpAddr), ConversationRow>,
    /// Clave: (intervalo, IP externa).
    pub destinations: BTreeMap<(DateTime<Utc>, IpAddr), DestinationRow>,
}

/// Calcula los resúmenes de unos flujos. Los flujos fuera de alcance
/// (`in_scope = false`, multicast y broadcast) no cuentan.
pub fn summarize(flows: &[TrafficFlow], lan: &LanSubnet, step: Step) -> TrafficSummary {
    let mut s = TrafficSummary::default();
    for f in flows.iter().filter(|f| f.in_scope) {
        let start = step.floor(f.first_ts);

        // Total de la red.
        for (bucket, v) in spread_volume(f, step, f.lan_volume(lan)) {
            s.total.entry(bucket).or_default().volume += v;
        }
        s.total.entry(start).or_default().flows += 1;

        // Cada extremo que es de la LAN, con su propia subida y bajada.
        let ends = [
            (f.src_ip, &f.src_mac, f.client_view()),
            (f.dst_ip, &f.dst_mac, f.server_view()),
        ];
        for (ip, mac, volume) in ends {
            if !lan.contains(ip) {
                continue;
            }
            for (bucket, v) in spread_volume(f, step, volume) {
                s.hosts.entry((bucket, ip, mac.clone())).or_default().volume += v;
            }
            s.hosts.entry((start, ip, mac.clone())).or_default().flows += 1;
        }

        // Conversación y destino externo: bytes y paquetes de los dos sentidos.
        let both = f.client_view();
        for (bucket, v) in spread_volume(f, step, both) {
            let conv = s
                .conversations
                .entry((bucket, f.src_ip, f.dst_ip))
                .or_insert(ConversationRow {
                    bytes: 0,
                    packets: 0,
                    flows: 0,
                    first_ts: f.first_ts,
                    last_ts: f.last_ts,
                });
            conv.bytes += v.bytes();
            conv.packets += v.packets();
            conv.first_ts = conv.first_ts.min(f.first_ts);
            conv.last_ts = conv.last_ts.max(f.last_ts);

            for ip in [f.src_ip, f.dst_ip] {
                if !lan.contains(ip) {
                    let d = s.destinations.entry((bucket, ip)).or_default();
                    d.bytes += v.bytes();
                    d.packets += v.packets();
                }
            }
        }
        if let Some(conv) = s.conversations.get_mut(&(start, f.src_ip, f.dst_ip)) {
            conv.flows += 1;
        }
        for ip in [f.src_ip, f.dst_ip] {
            if !lan.contains(ip) {
                s.destinations.entry((start, ip)).or_default().flows += 1;
            }
        }
    }
    s
}

/// Media, umbral (media + 2 desviaciones típicas) y qué valores lo superan.
///
/// La desviación típica es la "de población" (dividiendo entre n): se
/// describe el rango pedido entero, no una muestra de algo mayor. Si todos
/// los valores son iguales no hay picos.
#[derive(Debug, Clone, PartialEq)]
pub struct Peaks {
    pub mean: f64,
    pub threshold: f64,
    pub is_peak: Vec<bool>,
}

pub fn peaks(values: &[u64]) -> Peaks {
    if values.is_empty() {
        return Peaks {
            mean: 0.0,
            threshold: 0.0,
            is_peak: Vec::new(),
        };
    }
    // `as f64` pierde precisión solo por encima de 2^53 bytes (8 PB).
    #[allow(clippy::cast_precision_loss)]
    let xs: Vec<f64> = values.iter().map(|v| *v as f64).collect();
    #[allow(clippy::cast_precision_loss)]
    let n = xs.len() as f64;
    let mean = xs.iter().sum::<f64>() / n;
    let variance = xs.iter().map(|x| (x - mean).powi(2)).sum::<f64>() / n;
    let threshold = mean + 2.0 * variance.sqrt();
    Peaks {
        mean,
        threshold,
        is_peak: xs.iter().map(|x| *x > threshold).collect(),
    }
}

/// Tráfico de un host de la LAN en un rango.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct HostTraffic {
    pub ip: IpAddr,
    pub mac: String,
    pub volume: Volume,
    pub flows: u64,
}

/// Tráfico de una pareja cliente -> servidor en un rango.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ConversationTraffic {
    pub src_ip: IpAddr,
    pub dst_ip: IpAddr,
    pub bytes: u64,
    pub packets: u64,
    pub flows: u64,
    pub first_ts: DateTime<Utc>,
    pub last_ts: DateTime<Utc>,
}

/// Un intervalo de la serie de tráfico total.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct SeriesPoint {
    pub bucket: DateTime<Utc>,
    pub volume: Volume,
    pub flows: u64,
    pub peak: bool,
}

/// Serie de tráfico total con los picos marcados.
#[derive(Debug, Clone, PartialEq)]
pub struct Series {
    pub step: Step,
    pub points: Vec<SeriesPoint>,
    /// Media de bytes por intervalo en el rango.
    pub mean_bytes: f64,
    /// Media + 2 desviaciones típicas: por encima hay pico.
    pub threshold_bytes: f64,
}

/// Puntos máximos de una serie (por encima, mejor pedir `step=hour`).
pub const MAX_SERIES_POINTS: usize = 20_000;

/// Construye la serie: un punto por intervalo de `[from, to)`, con ceros
/// donde no hubo tráfico (si no, la media y los picos saldrían mal), y los
/// picos marcados sobre los bytes totales.
pub fn build_series(
    step: Step,
    from: DateTime<Utc>,
    to: DateTime<Utc>,
    data: &BTreeMap<DateTime<Utc>, TotalRow>,
) -> Series {
    let mut points = Vec::new();
    let mut bucket = step.floor(from);
    while bucket < to && points.len() < MAX_SERIES_POINTS {
        let row = data.get(&bucket).copied().unwrap_or_default();
        points.push(SeriesPoint {
            bucket,
            volume: row.volume,
            flows: row.flows,
            peak: false,
        });
        bucket += step.duration();
    }
    let totals: Vec<u64> = points.iter().map(|p| p.volume.bytes()).collect();
    let p = peaks(&totals);
    for (point, is_peak) in points.iter_mut().zip(p.is_peak) {
        point.peak = is_peak;
    }
    Series {
        step,
        points,
        mean_bytes: p.mean,
        threshold_bytes: p.threshold,
    }
}

/// Número de intervalos de `step` en `[from, to)`.
pub fn series_len(step: Step, from: DateTime<Utc>, to: DateTime<Utc>) -> i64 {
    let span = (to - step.floor(from)).num_milliseconds();
    let size = step.duration().num_milliseconds();
    (span + size - 1) / size
}

#[cfg(test)]
mod tests {
    use super::*;
    use chrono::TimeZone;

    fn at(h: u32, m: u32, s: u32) -> DateTime<Utc> {
        Utc.with_ymd_and_hms(2026, 12, 3, h, m, s)
            .single()
            .unwrap_or_default()
    }

    #[test]
    fn spread_follows_the_guide_example() {
        // 12:00:30 -> 12:02:00 con 900 bytes: 300 en 12:00 y 600 en 12:01.
        let parts = spread(at(12, 0, 30), at(12, 2, 0), Step::Minute, 900);
        assert_eq!(parts, vec![(at(12, 0, 0), 300), (at(12, 1, 0), 600)]);
    }

    #[test]
    fn instant_flow_goes_to_its_minute() {
        let parts = spread(at(12, 0, 30), at(12, 0, 30), Step::Minute, 7);
        assert_eq!(parts, vec![(at(12, 0, 0), 7)]);
    }

    #[test]
    fn spread_never_loses_or_invents_units() {
        for value in [0u64, 1, 2, 3, 10, 999, 1_000_003] {
            let parts = spread(at(12, 0, 17), at(12, 3, 41), Step::Minute, value);
            assert_eq!(parts.iter().map(|p| p.1).sum::<u64>(), value, "{value}");
        }
    }

    #[test]
    fn hourly_spread_groups_minutes() {
        let parts = spread(at(12, 59, 0), at(13, 1, 0), Step::Hour, 100);
        assert_eq!(parts, vec![(at(12, 0, 0), 50), (at(13, 0, 0), 50)]);
    }

    #[test]
    fn subnet_parsing_and_membership() {
        let lan: LanSubnet = "192.168.50.0/24".parse().unwrap_or_default();
        assert!(lan.contains("192.168.50.77".parse().unwrap_or(IpAddr::from([0; 4]))));
        assert!(!lan.contains("192.168.51.1".parse().unwrap_or(IpAddr::from([0; 4]))));
        assert!(!lan.contains("::1".parse().unwrap_or(IpAddr::from([0; 4]))));
        let odd: LanSubnet = "10.0.0.0/9".parse().unwrap_or_default();
        assert!(odd.contains(IpAddr::from([10, 127, 1, 1])));
        assert!(!odd.contains(IpAddr::from([10, 128, 1, 1])));
        assert!("192.168.50.0".parse::<LanSubnet>().is_err());
        assert!("192.168.50.0/33".parse::<LanSubnet>().is_err());
        assert!("fd00::/8".parse::<LanSubnet>().is_ok());
    }

    fn flow(src: [u8; 4], dst: [u8; 4], up: u64, down: u64) -> TrafficFlow {
        TrafficFlow {
            flow_id: Uuid::nil(),
            first_ts: at(12, 0, 30),
            last_ts: at(12, 2, 0),
            src_ip: src.into(),
            src_port: 50000,
            src_mac: "02:00:00:00:00:01".into(),
            dst_ip: dst.into(),
            dst_port: 443,
            dst_mac: "02:00:00:00:00:02".into(),
            protocol: 6,
            src2dst_bytes: up,
            dst2src_bytes: down,
            src2dst_packets: 3,
            dst2src_packets: 6,
            in_scope: true,
            expiration: Expiration::Inactividad,
        }
    }

    #[test]
    fn upload_and_download_depend_on_who_is_in_the_lan() {
        let lan = LanSubnet::default();
        // Cliente de la LAN: src2dst es subida.
        let out = flow([192, 168, 50, 9], [8, 8, 8, 8], 100, 900);
        assert_eq!(out.lan_volume(&lan).up_bytes, 100);
        // Cliente externo hacia un servidor de la LAN: al revés.
        let inbound = flow([8, 8, 8, 8], [192, 168, 50, 9], 100, 900);
        assert_eq!(inbound.lan_volume(&lan).up_bytes, 900);
    }

    #[test]
    fn summary_splits_by_minute_and_counts_flows_once() {
        let lan = LanSubnet::default();
        let s = summarize(
            &[flow([192, 168, 50, 9], [8, 8, 8, 8], 900, 90)],
            &lan,
            Step::Minute,
        );
        assert_eq!(s.total.len(), 2);
        assert_eq!(s.total[&at(12, 0, 0)].volume.up_bytes, 300);
        assert_eq!(s.total[&at(12, 1, 0)].volume.up_bytes, 600);
        assert_eq!(s.total.values().map(|r| r.flows).sum::<u64>(), 1);
        // Un host de la LAN (el servidor es externo) y un destino externo.
        let hosts: Vec<_> = s.hosts.keys().map(|k| k.1).collect();
        assert_eq!(hosts, vec![IpAddr::from([192, 168, 50, 9]); 2]);
        let dest_bytes: u64 = s.destinations.values().map(|d| d.bytes).sum();
        assert_eq!(dest_bytes, 990);
        let conv_flows: u64 = s.conversations.values().map(|c| c.flows).sum();
        assert_eq!(conv_flows, 1);
    }

    #[test]
    fn out_of_scope_flows_are_ignored() {
        let mut f = flow([192, 168, 50, 9], [224, 0, 0, 251], 50, 0);
        f.in_scope = false;
        let s = summarize(&[f], &LanSubnet::default(), Step::Minute);
        assert!(s.total.is_empty() && s.hosts.is_empty());
    }

    #[test]
    fn peaks_with_a_known_series() {
        // Media 20, desviación típica √2000 ≈ 44,7 -> umbral ≈ 109,4. Solo 120
        // lo supera.
        let p = peaks(&[0, 0, 0, 0, 120, 0]);
        assert!((p.mean - 20.0).abs() < 1e-9);
        assert!((p.threshold - (20.0 + 2.0 * 44.721_359_549_995_8)).abs() < 1e-6);
        assert_eq!(p.is_peak, vec![false, false, false, false, true, false]);
        // Serie plana: ningún pico.
        assert!(peaks(&[5, 5, 5]).is_peak.iter().all(|x| !x));
        assert!(peaks(&[]).is_peak.is_empty());
    }

    #[test]
    fn series_fills_gaps_with_zeros_and_marks_peaks() {
        let mut data = BTreeMap::new();
        let busy = TotalRow {
            volume: Volume {
                up_bytes: 1000,
                ..Volume::default()
            },
            flows: 3,
        };
        data.insert(at(12, 4, 0), busy);
        let s = build_series(Step::Minute, at(12, 0, 20), at(12, 10, 0), &data);
        assert_eq!(s.points.len(), 10);
        assert_eq!(s.points[0].bucket, at(12, 0, 0));
        assert_eq!(s.points[4].volume.bytes(), 1000);
        assert!(s.points[4].peak);
        assert_eq!(s.points.iter().filter(|p| p.peak).count(), 1);
        assert_eq!(series_len(Step::Minute, at(12, 0, 20), at(12, 10, 0)), 10);
        assert_eq!(series_len(Step::Hour, at(12, 0, 0), at(13, 0, 1)), 2);
    }

    #[test]
    fn default_step_depends_on_range() {
        assert_eq!(Step::for_range(TimeDelta::hours(24)), Step::Minute);
        assert_eq!(Step::for_range(TimeDelta::days(7)), Step::Minute);
        assert_eq!(Step::for_range(TimeDelta::days(30)), Step::Hour);
    }
}
