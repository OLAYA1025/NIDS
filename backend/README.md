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

### Problemas conocidos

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
