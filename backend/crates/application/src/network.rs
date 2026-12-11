//! Casos de uso de la red: destinos externos, dispositivos, resumen,
//! exportación, enriquecimiento (país, ASN, fabricante) y retención.

use std::collections::BTreeMap;
use std::net::IpAddr;
use std::sync::Arc;

use async_trait::async_trait;
use chrono::{DateTime, Utc};
use nids_domain::alert::{AlertEvent, AlertRecord};
use nids_domain::contract::FlowAlert;
use nids_domain::network::{
    AsnStat, CountryStat, Device, DomainStat, IpInfo, Overview, PurgeReport, Vendor, is_random_mac,
    oui,
};
use nids_domain::query::{Page, PageRequest, TimeRange};
use nids_domain::traffic::{
    ConversationTraffic, MAX_SERIES_POINTS, Series, Step, TotalRow, build_series, series_len,
};

use crate::ports::Clock;
use crate::traffic::{TrafficQuery, TrafficReader};
use crate::{AppError, PortError};

// ---------------------------------------------------------------- puertos

/// Base de país y ASN (ficheros `.mmdb`). Síncrona: es una búsqueda en
/// memoria.
pub trait IpInfoSource: Send + Sync {
    fn lookup(&self, ip: IpAddr) -> IpInfo;
}

/// Lista de fabricantes por OUI.
pub trait VendorSource: Send + Sync {
    fn vendor(&self, oui: [u8; 3]) -> Option<String>;
}

/// Caché `ip_info` (puerto de salida).
#[async_trait]
pub trait IpInfoStore: Send + Sync {
    /// IPs externas con tráfico que aún no están en la caché.
    async fn missing_ip_info(&self, limit: u32) -> Result<Vec<IpAddr>, PortError>;
    async fn save_ip_info(&self, items: &[(IpAddr, IpInfo)]) -> Result<(), PortError>;
}

/// Rankings de destinos externos.
#[async_trait]
pub trait DestinationReader: Send + Sync {
    async fn countries(
        &self,
        step: Step,
        range: &TimeRange,
        page: PageRequest,
    ) -> Result<Page<CountryStat>, PortError>;

    async fn asns(
        &self,
        step: Step,
        range: &TimeRange,
        page: PageRequest,
    ) -> Result<Page<AsnStat>, PortError>;

    /// Dominios consultados. Si `clients` no está vacío, solo los que
    /// preguntaron esas IPs.
    async fn domains(
        &self,
        range: &TimeRange,
        clients: &[IpAddr],
        page: PageRequest,
    ) -> Result<Page<DomainStat>, PortError>;
}

/// Inventario de dispositivos.
#[async_trait]
pub trait DeviceReader: Send + Sync {
    /// Ordenados por última vez visto, el más reciente primero.
    async fn list(&self, page: PageRequest) -> Result<Page<Device>, PortError>;
    async fn get(&self, mac: &str) -> Result<Option<Device>, PortError>;
    /// IPs que ha usado la MAC (concesiones y tráfico) hasta `range.to`.
    async fn ips(&self, mac: &str, range: &TimeRange) -> Result<Vec<IpAddr>, PortError>;
    /// Tráfico de la MAC por intervalo (subida y bajada del dispositivo).
    async fn totals(
        &self,
        mac: &str,
        step: Step,
        from: DateTime<Utc>,
        to: DateTime<Utc>,
    ) -> Result<BTreeMap<DateTime<Utc>, TotalRow>, PortError>;
    /// Alertas del rango donde `ip` o `target` es una de `ips`.
    async fn alerts(
        &self,
        ips: &[IpAddr],
        range: &TimeRange,
        page: PageRequest,
    ) -> Result<Page<AlertRecord>, PortError>;
}

#[async_trait]
pub trait OverviewReader: Send + Sync {
    async fn overview(&self, step: Step, range: &TimeRange) -> Result<Overview, PortError>;
}

/// Una alerta revisada con todo lo que se exporta.
#[derive(Debug, Clone, PartialEq)]
pub struct ExportItem {
    pub record: AlertRecord,
    pub flows: Vec<FlowAlert>,
    pub events: Vec<AlertEvent>,
}

/// Máximo de alertas por exportación.
pub const MAX_EXPORT: u32 = 10_000;

#[async_trait]
pub trait ExportReader: Send + Sync {
    /// Alertas `revisada` y `falsa_alarma` del rango, de la más antigua a la
    /// más reciente, como mucho `limit`.
    async fn reviewed(&self, range: &TimeRange, limit: u32) -> Result<Vec<ExportItem>, PortError>;
}

#[async_trait]
pub trait RetentionStore: Send + Sync {
    /// Borra lo que haya superado su plazo (ver `network::retention`).
    async fn purge(&self, now: DateTime<Utc>) -> Result<PurgeReport, PortError>;
}

// ---------------------------------------------------------- enriquecimiento

/// Fabricante de una MAC. Sin lista de fabricantes: desconocido.
pub fn vendor_of(mac: &str, source: Option<&dyn VendorSource>) -> Vendor {
    if is_random_mac(mac) {
        return Vendor::Random;
    }
    match (source, oui(mac)) {
        (Some(s), Some(o)) => s.vendor(o).map_or(Vendor::Unknown, Vendor::Known),
        _ => Vendor::Unknown,
    }
}

/// Rellena la caché `ip_info` poco a poco.
pub struct EnrichIps {
    store: Arc<dyn IpInfoStore>,
    source: Arc<dyn IpInfoSource>,
}

impl std::fmt::Debug for EnrichIps {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("EnrichIps").finish_non_exhaustive()
    }
}

/// IPs por vuelta.
const ENRICH_BATCH: u32 = 500;

impl EnrichIps {
    pub fn new(store: Arc<dyn IpInfoStore>, source: Arc<dyn IpInfoSource>) -> Self {
        Self { store, source }
    }

    /// Una vuelta: devuelve cuántas IPs ha añadido a la caché.
    pub async fn step(&self) -> Result<usize, PortError> {
        let ips = self.store.missing_ip_info(ENRICH_BATCH).await?;
        if ips.is_empty() {
            return Ok(0);
        }
        let items: Vec<(IpAddr, IpInfo)> = ips
            .into_iter()
            .map(|ip| (ip, self.source.lookup(ip)))
            .collect();
        self.store.save_ip_info(&items).await?;
        Ok(items.len())
    }
}

// --------------------------------------------------------------- servicios

/// Un dispositivo con su fabricante ya resuelto.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DeviceView {
    pub device: Device,
    pub vendor: Vendor,
}

/// Parámetros con rango y página, tal como llegan.
#[derive(Debug, Clone, Copy, Default)]
pub struct RangeQuery {
    pub from: Option<DateTime<Utc>>,
    pub to: Option<DateTime<Utc>>,
    pub page: Option<u32>,
    pub page_size: Option<u32>,
}

/// Las piezas que necesita `NetworkService` (un `struct` en vez de siete
/// parámetros sueltos).
#[derive(Clone)]
pub struct NetworkPorts {
    pub destinations: Arc<dyn DestinationReader>,
    pub devices: Arc<dyn DeviceReader>,
    pub traffic: Arc<dyn TrafficReader>,
    pub overview: Arc<dyn OverviewReader>,
    pub export: Arc<dyn ExportReader>,
    pub vendors: Option<Arc<dyn VendorSource>>,
    pub clock: Arc<dyn Clock>,
}

impl std::fmt::Debug for NetworkPorts {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("NetworkPorts").finish_non_exhaustive()
    }
}

/// Todo lo de la red que consulta el panel.
#[derive(Debug)]
pub struct NetworkService {
    p: NetworkPorts,
}

impl NetworkService {
    pub fn new(p: NetworkPorts) -> Self {
        Self { p }
    }

    fn resolve(&self, q: &RangeQuery) -> Result<(TimeRange, Step, PageRequest), AppError> {
        let range = TimeRange::resolve(q.from, q.to, self.p.clock.now())?;
        let step = Step::for_range(range.duration());
        let page = PageRequest::resolve(q.page, q.page_size)?;
        Ok((range, step, page))
    }

    fn view(&self, device: Device) -> DeviceView {
        let vendor = vendor_of(&device.mac, self.p.vendors.as_deref());
        DeviceView { device, vendor }
    }

    pub async fn countries(&self, q: RangeQuery) -> Result<Page<CountryStat>, AppError> {
        let (range, step, page) = self.resolve(&q)?;
        Ok(self.p.destinations.countries(step, &range, page).await?)
    }

    pub async fn asns(&self, q: RangeQuery) -> Result<Page<AsnStat>, AppError> {
        let (range, step, page) = self.resolve(&q)?;
        Ok(self.p.destinations.asns(step, &range, page).await?)
    }

    pub async fn domains(&self, q: RangeQuery) -> Result<Page<DomainStat>, AppError> {
        let (range, _, page) = self.resolve(&q)?;
        Ok(self.p.destinations.domains(&range, &[], page).await?)
    }

    pub async fn devices(&self, q: RangeQuery) -> Result<Page<DeviceView>, AppError> {
        let page = PageRequest::resolve(q.page, q.page_size)?;
        Ok(self.p.devices.list(page).await?.map(|d| self.view(d)))
    }

    pub async fn device(&self, mac: &str) -> Result<DeviceView, AppError> {
        let mac = mac.to_ascii_lowercase();
        let device = self
            .p
            .devices
            .get(&mac)
            .await?
            .ok_or(AppError::NotFound("dispositivo"))?;
        Ok(self.view(device))
    }

    /// Serie de tráfico de un dispositivo, con picos, igual que la general.
    pub async fn device_traffic(&self, mac: &str, q: TrafficQuery) -> Result<Series, AppError> {
        let mac = self.device(mac).await?.device.mac;
        let range = TimeRange::resolve(q.from, q.to, self.p.clock.now())?;
        let step = q.step.unwrap_or_else(|| Step::for_range(range.duration()));
        let points = series_len(step, range.from, range.to);
        if points > i64::try_from(MAX_SERIES_POINTS).unwrap_or(i64::MAX) {
            return Err(AppError::Invalid(format!(
                "la serie tendría {points} puntos (máximo {MAX_SERIES_POINTS}); usa step=hour"
            )));
        }
        let data = self
            .p
            .devices
            .totals(&mac, step, step.floor(range.from), range.to)
            .await?;
        Ok(build_series(step, range.from, range.to, &data))
    }

    pub async fn device_conversations(
        &self,
        mac: &str,
        q: RangeQuery,
    ) -> Result<Page<ConversationTraffic>, AppError> {
        let (range, step, page) = self.resolve(&q)?;
        let ips = self.device_ips(mac, &range).await?;
        if ips.is_empty() {
            return Ok(Page::empty(page));
        }
        Ok(self
            .p
            .traffic
            .top_conversations(step, &range, &ips, page)
            .await?)
    }

    pub async fn device_domains(
        &self,
        mac: &str,
        q: RangeQuery,
    ) -> Result<Page<DomainStat>, AppError> {
        let (range, _, page) = self.resolve(&q)?;
        let ips = self.device_ips(mac, &range).await?;
        if ips.is_empty() {
            return Ok(Page::empty(page));
        }
        Ok(self.p.destinations.domains(&range, &ips, page).await?)
    }

    pub async fn device_alerts(
        &self,
        mac: &str,
        q: RangeQuery,
    ) -> Result<Page<AlertRecord>, AppError> {
        let (range, _, page) = self.resolve(&q)?;
        let ips = self.device_ips(mac, &range).await?;
        if ips.is_empty() {
            return Ok(Page::empty(page));
        }
        Ok(self.p.devices.alerts(&ips, &range, page).await?)
    }

    async fn device_ips(&self, mac: &str, range: &TimeRange) -> Result<Vec<IpAddr>, AppError> {
        let mac = self.device(mac).await?.device.mac;
        Ok(self.p.devices.ips(&mac, range).await?)
    }

    pub async fn overview(&self, q: RangeQuery) -> Result<Overview, AppError> {
        let (range, step, _) = self.resolve(&q)?;
        Ok(self.p.overview.overview(step, &range).await?)
    }

    pub async fn export(&self, q: RangeQuery) -> Result<Vec<ExportItem>, AppError> {
        let range = TimeRange::resolve(q.from, q.to, self.p.clock.now())?;
        Ok(self.p.export.reviewed(&range, MAX_EXPORT).await?)
    }
}

/// Tarea diaria de retención.
pub struct Retention {
    store: Arc<dyn RetentionStore>,
    clock: Arc<dyn Clock>,
}

impl std::fmt::Debug for Retention {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Retention").finish_non_exhaustive()
    }
}

impl Retention {
    pub fn new(store: Arc<dyn RetentionStore>, clock: Arc<dyn Clock>) -> Self {
        Self { store, clock }
    }

    pub async fn run(&self) -> Result<PurgeReport, PortError> {
        self.store.purge(self.clock.now()).await
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::Mutex;

    struct Vendors;
    impl VendorSource for Vendors {
        fn vendor(&self, oui: [u8; 3]) -> Option<String> {
            (oui == [0x00, 0x16, 0x32]).then(|| "Samsung Electronics".to_owned())
        }
    }

    #[test]
    fn vendor_rules() {
        let v: &dyn VendorSource = &Vendors;
        assert_eq!(
            vendor_of("00:16:32:4a:7e:15", Some(v)),
            Vendor::Known("Samsung Electronics".into())
        );
        assert_eq!(vendor_of("7a:3f:c2:91:0d:44", Some(v)), Vendor::Random);
        assert_eq!(vendor_of("00:11:22:33:44:55", Some(v)), Vendor::Unknown);
        // Sin lista de fabricantes: desconocido, pero la aleatoria se sigue
        // reconociendo.
        assert_eq!(vendor_of("00:16:32:4a:7e:15", None), Vendor::Unknown);
        assert_eq!(vendor_of("7a:3f:c2:91:0d:44", None), Vendor::Random);
    }

    #[derive(Default)]
    struct MemoryCache {
        missing: Mutex<Vec<IpAddr>>,
        saved: Mutex<Vec<(IpAddr, IpInfo)>>,
    }

    #[async_trait]
    impl IpInfoStore for MemoryCache {
        async fn missing_ip_info(&self, _: u32) -> Result<Vec<IpAddr>, PortError> {
            Ok(self
                .missing
                .lock()
                .map(|mut m| std::mem::take(&mut *m))
                .unwrap_or_default())
        }
        async fn save_ip_info(&self, items: &[(IpAddr, IpInfo)]) -> Result<(), PortError> {
            if let Ok(mut s) = self.saved.lock() {
                s.extend_from_slice(items);
            }
            Ok(())
        }
    }

    struct Spain;
    impl IpInfoSource for Spain {
        fn lookup(&self, _: IpAddr) -> IpInfo {
            IpInfo {
                country: Some("ES".into()),
                asn: Some(3352),
                as_org: Some("TELEFONICA".into()),
            }
        }
    }

    #[tokio::test]
    async fn enrichment_caches_missing_ips_once() {
        let cache = Arc::new(MemoryCache::default());
        if let Ok(mut m) = cache.missing.lock() {
            m.push(IpAddr::from([8, 8, 8, 8]));
        }
        let task = EnrichIps::new(cache.clone(), Arc::new(Spain));
        assert_eq!(task.step().await.ok(), Some(1));
        assert_eq!(task.step().await.ok(), Some(0));
        let saved = cache.saved.lock().map(|s| s.clone()).unwrap_or_default();
        assert_eq!(saved[0].1.country.as_deref(), Some("ES"));
    }
}
