# Backend del panel

Aquí va el backend en Rust (Axum y SQLx): lee los ficheros JSONL del detector y del colector, los guarda en PostgreSQL y ofrece la API del panel.

Guía para empezar: [docs/fase2/guia-backend.md](../docs/fase2/guia-backend.md).

Decisiones tomadas: [DECISIONES.md](DECISIONES.md).

El esqueleto ya está creado (equivale a `cargo new --name nids-backend .`); no hay que repetirlo.

## Arrancar

Necesitas [Rust](https://rustup.rs) (la versión la fija `rust-toolchain.toml`) y Docker. Desde la **raíz del repositorio**, porque `NIDS_DATA_DIR` es relativa a ella:

```bash
cp .env.example .env
docker compose up -d
cargo run --manifest-path backend/Cargo.toml
```

El backend aplica solo las migraciones pendientes (los scripts SQL que crean las tablas). Para comprobarlo: <http://127.0.0.1:8080/api/v1/health>. La documentación de la API está en <http://127.0.0.1:8080/api/docs/>.

### La cuenta

Todas las rutas piden haber entrado, salvo el login, `/health` y `/api/docs`. Solo hay una cuenta, que se crea una vez (la contraseña se pide por teclado y no se ve al escribirla):

```bash
cargo run --manifest-path backend/Cargo.toml -- create-user --username ana
```

Para cambiar la contraseña, el mismo comando con `--reset`. También cierra las sesiones abiertas.

### Países, redes y fabricantes (opcional)

Sin estos ficheros, el panel muestra "desconocido" y todo lo demás funciona. No se versionan: guárdalos en `data/raw/`, que git ignora, y pon su ruta en `.env`. Se leen al arrancar.

| Variable | Fichero | Dónde |
|---|---|---|
| `NIDS_GEOIP_COUNTRY` | Países, en formato MMDB (unos 8 MB) | [DB-IP Country Lite](https://db-ip.com/db/download/ip-to-country-lite) |
| `NIDS_GEOIP_ASN` | Redes (ASN), en formato MMDB (unos 9 MB) | [DB-IP ASN Lite](https://db-ip.com/db/download/ip-to-asn-lite) |
| `NIDS_OUI_FILE` | Fabricantes (unos 4 MB) | [`oui.csv` del IEEE](https://standards-oui.ieee.org/oui/oui.csv) o [`manuf` de Wireshark](https://www.wireshark.org/download/automated/data/manuf) |

Si un fichero `.mmdb` viene comprimido (`.gz`), hay que descomprimirlo. También valen las bases GeoLite2 de MaxMind.

Las bases de DB-IP son gratuitas con licencia CC BY 4.0: las páginas del panel que muestren países o redes deben llevar un enlace a [DB-IP.com](https://db-ip.com).

### Problemas conocidos

Si al compilar sale `found invalid metadata files for crate`, repite con menos compilaciones a la vez: `cargo test -j 3`. Nos pasó una vez en Windows y así se arregló; puede ser falta de memoria, pero no está confirmado.

La carpeta `target/` puede ocupar más de 15 GB. `cargo clean` la vacía; la siguiente compilación tardará más.

En Windows, si Docker dice que el puerto 5432 no está disponible, mira si el sistema lo tiene reservado con `netsh interface ipv4 show excludedportrange protocol=tcp`.

## Desarrollo

Desde `backend/`, con PostgreSQL en marcha (cada test crea y borra su propia base de datos):

```bash
cargo fmt
cargo clippy --all-targets -- -D warnings
cargo test
```

`sqlx::query!` comprueba las consultas al compilar. Al cambiar una consulta o una migración hay que actualizar `.sqlx/`, que se versiona para poder compilar sin base de datos:

```bash
cargo install sqlx-cli --version 0.9.1 --locked --no-default-features --features postgres   # solo una vez
sqlx migrate run
cargo sqlx prepare
```
