//! Escribe bases `.mmdb` mínimas, con datos inventados, para no versionar ninguna real.
//! Formato: <https://maxmind.github.io/MaxMind-DB/>.

use std::net::IpAddr;

use sqlx::types::ipnet::IpNet;

pub enum Field {
    Text(&'static str),
    Number(u32),
    Map(Vec<(&'static str, Field)>),
}

/// Un nodo del árbol: adónde lleva el bit 0 y adónde el 1.
#[derive(Clone, Copy)]
enum Branch {
    Empty,
    Node(usize),
    Data(usize),
}

pub fn build(networks: &[(&str, Field)]) -> Vec<u8> {
    let mut data = Vec::new();
    let mut nodes = vec![[Branch::Empty; 2]];
    for (network, record) in networks {
        let offset = data.len();
        write(&mut data, record);
        let network: IpNet = network.parse().unwrap();
        // El árbol es de IPv6; las IPv4 cuelgan de `::/96`.
        let (address, length) = match network.addr() {
            IpAddr::V4(ip) => (u128::from(u32::from(ip)), 96 + network.prefix_len()),
            IpAddr::V6(ip) => (u128::from(ip), network.prefix_len()),
        };
        let mut node = 0;
        for depth in 0..length {
            let bit = (address >> (127 - depth) & 1) as usize;
            if depth + 1 == length {
                nodes[node][bit] = Branch::Data(offset);
            } else if let Branch::Node(next) = nodes[node][bit] {
                node = next;
            } else {
                nodes.push([Branch::Empty; 2]);
                nodes[node][bit] = Branch::Node(nodes.len() - 1);
                node = nodes.len() - 1;
            }
        }
    }

    let count = nodes.len();
    let mut file = Vec::new();
    for branch in nodes.into_iter().flatten() {
        let value = match branch {
            Branch::Empty => count,
            Branch::Node(node) => node,
            Branch::Data(offset) => count + 16 + offset,
        };
        file.extend(&(value as u32).to_be_bytes()[1..]);
    }
    file.extend([0; 16]);
    file.extend(data);
    file.extend(b"\xab\xcd\xefMaxMind.com");
    // Un mapa de 9 entradas; los números pequeños van como uint16 salvo los indicados.
    file.push(7 << 5 | 9);
    for (key, kind, value) in [
        ("binary_format_major_version", 5, 2),
        ("binary_format_minor_version", 5, 0),
        ("ip_version", 5, 6),
        ("record_size", 5, 24),
        ("node_count", 6, count as u32),
    ] {
        write(&mut file, &Field::Text(key));
        write_number(&mut file, kind, value);
    }
    write(&mut file, &Field::Text("build_epoch"));
    file.extend([1, 9 - 7, 1]); // uint64 de un byte
    write(&mut file, &Field::Text("database_type"));
    write(&mut file, &Field::Text("Prueba"));
    write(&mut file, &Field::Text("description"));
    write(&mut file, &Field::Map(Vec::new()));
    write(&mut file, &Field::Text("languages"));
    file.extend([0, 11 - 7]); // lista vacía
    file
}

fn write(out: &mut Vec<u8>, field: &Field) {
    match field {
        Field::Text(text) => {
            // A partir de 29, el tamaño sigue en el byte siguiente.
            out.push(2 << 5 | text.len().min(29) as u8);
            if text.len() >= 29 {
                out.push((text.len() - 29) as u8);
            }
            out.extend(text.as_bytes());
        }
        Field::Number(number) => write_number(out, 6, *number),
        Field::Map(entries) => {
            out.push(7 << 5 | entries.len() as u8);
            for (key, value) in entries {
                write(out, &Field::Text(key));
                write(out, value);
            }
        }
    }
}

fn write_number(out: &mut Vec<u8>, kind: u8, number: u32) {
    let bytes = number.to_be_bytes();
    let significant = &bytes[(number.leading_zeros() / 8) as usize..];
    out.push(kind << 5 | significant.len() as u8);
    out.extend(significant);
}
