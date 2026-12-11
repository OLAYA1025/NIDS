//! Enriquecimiento: país y ASN desde ficheros `.mmdb` (DB-IP Lite o MaxMind
//! GeoLite2) y fabricante desde la lista de OUI (IEEE `oui.csv` o el
//! fichero `manuf` de Wireshark).
//!
//! Las bases se descargan aparte y no van en git (ver la guía del backend).
//! Si falta alguna, el backend sigue funcionando y muestra "desconocido".

use std::collections::HashMap;
use std::net::IpAddr;
use std::path::Path;

use maxminddb::{Reader, geoip2};
use nids_application::network::{IpInfoSource, VendorSource};
use nids_domain::network::IpInfo;

/// Error al abrir una base o una lista.
#[derive(Debug)]
pub struct EnrichError(pub String);

impl std::fmt::Display for EnrichError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.0)
    }
}

impl std::error::Error for EnrichError {}

/// Bases de país y de ASN. Cualquiera de las dos puede faltar.
pub struct GeoIp {
    country: Option<Reader<Vec<u8>>>,
    asn: Option<Reader<Vec<u8>>>,
}

impl std::fmt::Debug for GeoIp {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("GeoIp")
            .field("country", &self.country.is_some())
            .field("asn", &self.asn.is_some())
            .finish()
    }
}

fn open(path: &Path) -> Result<Reader<Vec<u8>>, EnrichError> {
    Reader::open_readfile(path)
        .map_err(|e| EnrichError(format!("no se pudo abrir {}: {e}", path.display())))
}

impl GeoIp {
    /// Abre las bases indicadas. `None` si no se indica ninguna.
    pub fn open(country: Option<&Path>, asn: Option<&Path>) -> Result<Option<Self>, EnrichError> {
        if country.is_none() && asn.is_none() {
            return Ok(None);
        }
        Ok(Some(Self {
            country: country.map(open).transpose()?,
            asn: asn.map(open).transpose()?,
        }))
    }
}

impl IpInfoSource for GeoIp {
    fn lookup(&self, ip: IpAddr) -> IpInfo {
        // Un error de búsqueda equivale a "no está en la base": desconocido.
        let country = self.country.as_ref().and_then(|r| {
            r.lookup(ip)
                .ok()?
                .decode::<geoip2::Country>()
                .ok()??
                .country
                .iso_code
                .map(str::to_owned)
        });
        let asn = self
            .asn
            .as_ref()
            .and_then(|r| r.lookup(ip).ok()?.decode::<geoip2::Asn>().ok().flatten());
        IpInfo {
            country,
            asn: asn.as_ref().and_then(|a| a.autonomous_system_number),
            as_org: asn
                .as_ref()
                .and_then(|a| a.autonomous_system_organization)
                .map(str::to_owned),
        }
    }
}

/// Fabricantes por OUI (los 3 primeros bytes de la MAC).
#[derive(Debug, Default)]
pub struct OuiTable {
    vendors: HashMap<[u8; 3], String>,
}

impl OuiTable {
    pub fn open(path: &Path) -> Result<Self, EnrichError> {
        let text = std::fs::read(path)
            .map_err(|e| EnrichError(format!("no se pudo leer {}: {e}", path.display())))?;
        let table = Self::parse(&String::from_utf8_lossy(&text));
        if table.is_empty() {
            return Err(EnrichError(format!(
                "{} no parece una lista de fabricantes (oui.csv del IEEE o manuf de Wireshark)",
                path.display()
            )));
        }
        Ok(table)
    }

    /// Entiende los dos formatos:
    ///
    /// - IEEE `oui.csv`: `MA-L,00163A,"Samsung Electronics Co.,Ltd",dirección`
    /// - Wireshark `manuf`: `00:16:32<TAB>SamsungE<TAB>Samsung Electronics Co.,Ltd`
    ///   (las líneas con máscara, como `00:1B:C5:00:00/36`, son bloques más
    ///   pequeños que un OUI y se saltan).
    pub fn parse(text: &str) -> Self {
        let mut vendors = HashMap::new();
        for line in text.lines() {
            let line = line.trim();
            if line.is_empty() || line.starts_with('#') {
                continue;
            }
            let parsed = if line.contains('\t') {
                parse_manuf(line)
            } else {
                parse_ieee_csv(line)
            };
            if let Some((oui, name)) = parsed {
                vendors.entry(oui).or_insert(name);
            }
        }
        Self { vendors }
    }

    pub fn len(&self) -> usize {
        self.vendors.len()
    }

    pub fn is_empty(&self) -> bool {
        self.vendors.is_empty()
    }
}

fn hex_oui(text: &str) -> Option<[u8; 3]> {
    if text.contains('/') {
        return None;
    }
    let digits: String = text.chars().filter(char::is_ascii_hexdigit).collect();
    if digits.len() != 6 {
        return None;
    }
    let b = |i: usize| u8::from_str_radix(digits.get(i..i + 2)?, 16).ok();
    Some([b(0)?, b(2)?, b(4)?])
}

fn parse_manuf(line: &str) -> Option<([u8; 3], String)> {
    let mut cols = line.split('\t');
    let oui = hex_oui(cols.next()?.trim())?;
    let short = cols.next().map(str::trim).unwrap_or_default();
    let long = cols.next().map(str::trim).unwrap_or_default();
    let name = if long.is_empty() { short } else { long };
    (!name.is_empty()).then(|| (oui, name.to_owned()))
}

fn parse_ieee_csv(line: &str) -> Option<([u8; 3], String)> {
    let fields = split_csv(line);
    if fields.len() < 3 || fields[0] != "MA-L" {
        return None;
    }
    let name = fields[2].trim();
    if name.is_empty() {
        return None;
    }
    Some((hex_oui(&fields[1])?, name.to_owned()))
}

/// CSV con comillas (los nombres llevan comas: "Samsung Electronics Co.,Ltd").
fn split_csv(line: &str) -> Vec<String> {
    let mut out = vec![String::new()];
    let mut quoted = false;
    let mut chars = line.chars().peekable();
    while let Some(c) = chars.next() {
        match c {
            '"' if quoted && chars.peek() == Some(&'"') => {
                chars.next();
                push(&mut out, '"');
            }
            '"' => quoted = !quoted,
            ',' if !quoted => out.push(String::new()),
            c => push(&mut out, c),
        }
    }
    out
}

fn push(out: &mut [String], c: char) {
    if let Some(last) = out.last_mut() {
        last.push(c);
    }
}

impl VendorSource for OuiTable {
    fn vendor(&self, oui: [u8; 3]) -> Option<String> {
        self.vendors.get(&oui).cloned()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ieee_csv_with_quoted_commas() {
        let t = OuiTable::parse(
            "Registry,Assignment,Organization Name,Organization Address\n\
             MA-L,00163A,\"Samsung Electronics Co.,Ltd\",\"Suwon, KR\"\n\
             MA-M,00163A1,Otra,Algo\n",
        );
        assert_eq!(t.len(), 1);
        assert_eq!(
            t.vendor([0x00, 0x16, 0x3a]).as_deref(),
            Some("Samsung Electronics Co.,Ltd")
        );
    }

    #[test]
    fn wireshark_manuf_uses_the_long_name() {
        let t = OuiTable::parse(
            "# comentario\n\
             00:16:32\tSamsungE\tSamsung Electronics Co.,Ltd\n\
             CC:EB:5E\tXiaomiCo\n\
             00:1B:C5:00:00/36\tConverg\tConverging Systems Inc.\n",
        );
        assert_eq!(t.len(), 2);
        assert_eq!(
            t.vendor([0x00, 0x16, 0x32]).as_deref(),
            Some("Samsung Electronics Co.,Ltd")
        );
        assert_eq!(t.vendor([0xcc, 0xeb, 0x5e]).as_deref(), Some("XiaomiCo"));
    }

    #[test]
    fn a_file_that_is_not_a_vendor_list_is_rejected() {
        let dir = tempfile::tempdir().unwrap_or_else(|e| panic!("{e}"));
        let path = dir.path().join("x.txt");
        std::fs::write(&path, "hola\nmundo\n").unwrap_or_default();
        assert!(OuiTable::open(&path).is_err());
        assert!(OuiTable::open(&dir.path().join("no-existe")).is_err());
    }

    #[test]
    fn no_geoip_paths_means_no_source() {
        assert!(matches!(GeoIp::open(None, None), Ok(None)));
        assert!(GeoIp::open(Some(Path::new("no-existe.mmdb")), None).is_err());
    }
}
