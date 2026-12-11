//! Datos que no vienen en el contrato: país y ASN de una IP, y fabricante de una MAC.
//!
//! Salen de ficheros que cada uno descarga por su cuenta (ver `README.md`). Si
//! falta alguno, lo suyo queda como desconocido y lo demás funciona.

use std::collections::HashMap;
use std::fs;
use std::net::IpAddr;
use std::path::Path;

use maxminddb::{Reader, geoip2};

#[derive(Default)]
pub struct Enrichment {
    countries: Option<Reader<Vec<u8>>>,
    asns: Option<Reader<Vec<u8>>>,
    vendors: Vendors,
}

#[derive(PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct Country {
    /// ISO 3166-1, dos letras.
    pub code: String,
    pub name: Option<String>,
}

#[derive(PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct Asn {
    pub number: u32,
    pub organization: Option<String>,
}

impl Enrichment {
    pub fn load(country: Option<&Path>, asn: Option<&Path>, oui: Option<&Path>) -> Self {
        Self {
            countries: country.and_then(open_database),
            asns: asn.and_then(open_database),
            vendors: oui.map(Vendors::load).unwrap_or_default(),
        }
    }

    pub fn country(&self, ip: IpAddr) -> Option<Country> {
        let found = self.countries.as_ref()?.lookup(ip).ok()?;
        let country = found.decode::<geoip2::Country>().ok()??.country;
        Some(Country {
            code: country.iso_code?.to_owned(),
            name: country
                .names
                .spanish
                .or(country.names.english)
                .map(str::to_owned),
        })
    }

    pub fn asn(&self, ip: IpAddr) -> Option<Asn> {
        let found = self.asns.as_ref()?.lookup(ip).ok()?;
        let asn = found.decode::<geoip2::Asn>().ok()??;
        Some(Asn {
            number: asn.autonomous_system_number?,
            organization: asn.autonomous_system_organization.map(str::to_owned),
        })
    }

    pub fn vendor(&self, mac: &str) -> Option<&str> {
        self.vendors.of(mac)
    }
}

fn open_database(path: &Path) -> Option<Reader<Vec<u8>>> {
    Reader::open_readfile(path)
        .inspect_err(|error| {
            tracing::warn!(path = %path.display(), %error, "base no disponible: saldrá \"desconocido\"");
        })
        .ok()
}

/// Fabricantes por el comienzo de la MAC. La mayoría de prefijos son de 24 bits,
/// pero algunos se reparten en trozos de 28 o 36.
#[derive(Default)]
struct Vendors(HashMap<(u32, u64), String>);

impl Vendors {
    fn load(path: &Path) -> Self {
        let vendors = match fs::read(path) {
            Ok(bytes) => Self::parse(&String::from_utf8_lossy(&bytes)),
            Err(error) => {
                tracing::warn!(path = %path.display(), %error, "lista de fabricantes no disponible");
                return Self::default();
            }
        };
        if vendors.0.is_empty() {
            tracing::warn!(path = %path.display(), "la lista de fabricantes no tiene ninguno");
        }
        vendors
    }

    /// Admite `oui.csv` y `oui.txt` del IEEE, y `manuf` de Wireshark.
    fn parse(text: &str) -> Self {
        Self(text.lines().filter_map(parse_vendor).collect())
    }

    fn of(&self, mac: &str) -> Option<&str> {
        let (bits, mac) = parse_prefix(mac)?;
        [36, 28, 24]
            .iter()
            .find_map(|length| self.0.get(&(*length, mac >> (bits - length))))
            .map(String::as_str)
    }
}

fn parse_vendor(line: &str) -> Option<((u32, u64), String)> {
    let (prefix, name) = if line.starts_with("MA-") {
        let mut fields = line.splitn(3, ',').skip(1);
        (fields.next()?, csv_field(fields.next()?))
    } else if let Some((prefix, name)) = line.split_once("(hex)") {
        (prefix, name.to_owned())
    } else {
        // Prefijo, nombre corto y nombre largo, que a veces falta.
        let mut fields = line.split('\t');
        (fields.next()?, fields.next_back()?.to_owned())
    };
    let name = name.trim();
    (!name.is_empty()).then_some((parse_prefix(prefix.trim())?, name.to_owned()))
}

/// El primer campo de `rest`, que va entre comillas si lleva comas.
fn csv_field(rest: &str) -> String {
    let Some(quoted) = rest.strip_prefix('"') else {
        return rest.split(',').next().unwrap_or_default().to_owned();
    };
    let mut field = String::new();
    let mut chars = quoted.chars().peekable();
    while let Some(char) = chars.next() {
        match char {
            // Dos comillas seguidas son una comilla del texto.
            '"' if chars.next_if_eq(&'"').is_some() => field.push('"'),
            '"' => break,
            _ => field.push(char),
        }
    }
    field
}

/// Cuántos bits tiene un prefijo (`00:16:32`, `00-16-32`, `001632` o
/// `00:55:DA:00:00:00/28`) y su valor.
fn parse_prefix(text: &str) -> Option<(u32, u64)> {
    let (digits, length) = match text.split_once('/') {
        Some((digits, length)) => (digits, Some(length.parse::<u32>().ok()?)),
        None => (text, None),
    };
    let digits: String = digits.chars().filter(|c| !matches!(c, ':' | '-')).collect();
    if !(6..=12).contains(&digits.len()) {
        return None;
    }
    let value = u64::from_str_radix(&digits, 16).ok()?;
    let bits = digits.len() as u32 * 4;
    let length = length.unwrap_or(bits);
    (24..=bits)
        .contains(&length)
        .then(|| (length, value >> (bits - length)))
}

#[cfg(test)]
mod tests {
    use super::*;

    const CSV: &str = "Registry,Assignment,Organization Name,Organization Address\n\
        MA-L,001632,\"Samsung \"\"Electronics\"\", Ltd\",Suwon KR\n\
        MA-L,0055DA,IEEE Registration Authority,Piscataway US\n\
        MA-M,0055DA1,Trozo de 28,Calle\n\
        MA-S,0055DA123,Trozo de 36,Calle\n";

    const TXT: &str = "OUI/MA-L      Organization\n\n\
        00-16-32   (hex)\t\tSamsung \"Electronics\", Ltd\n\
        001632     (base 16)\t\tSamsung \"Electronics\", Ltd\n\t\t\t\tSuwon\n";

    const MANUF: &str = "# comentario\n\
        00:16:32\tSamsung\tSamsung \"Electronics\", Ltd\n\
        00:55:DA:00:00:00/28\tOtro\tTrozo de 28\n\
        02:07:01\tSolo corto\n";

    #[test]
    fn every_usual_format_is_understood() {
        for text in [CSV, TXT, MANUF] {
            let vendors = Vendors::parse(text);
            assert_eq!(
                vendors.of("00:16:32:4a:7e:15"),
                Some("Samsung \"Electronics\", Ltd")
            );
            assert_eq!(vendors.of("00:16:33:4a:7e:15"), None);
        }
        let manuf = Vendors::parse(MANUF);
        assert_eq!(manuf.of("00:55:da:0f:00:01"), Some("Trozo de 28"));
        assert_eq!(manuf.of("00:55:da:1f:00:01"), None);
        assert_eq!(manuf.of("02:07:01:00:00:01"), Some("Solo corto"));
    }

    #[test]
    fn the_longest_prefix_wins() {
        let vendors = Vendors::parse(CSV);
        assert_eq!(vendors.of("00:55:da:12:3f:ff"), Some("Trozo de 36"));
        assert_eq!(vendors.of("00:55:da:12:4f:ff"), Some("Trozo de 28"));
        assert_eq!(
            vendors.of("00:55:da:22:4f:ff"),
            Some("IEEE Registration Authority")
        );
    }

    #[test]
    fn nonsense_is_ignored() {
        for text in [
            "",
            "hola",
            "\t",
            "MA-L",
            "MA-L,xyz,Nombre",
            "00:16:32",
            "00:16:32/99\tX",
        ] {
            assert!(Vendors::parse(text).0.is_empty(), "{text:?}");
        }
        assert_eq!(Vendors::parse(CSV).of("no es una mac"), None);
    }
}
