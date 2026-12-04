# Backend del panel

Aquí va el backend en Rust (Axum y SQLx): lee los ficheros JSONL del detector y del colector, los guarda en PostgreSQL y ofrece la API del panel.

Guía para empezar: [docs/fase2/guia-backend.md](../docs/fase2/guia-backend.md).

Para crear el esqueleto, dentro de esta carpeta:

```bash
cargo new --name nids-backend .
```

El esqueleto lo crea la persona del equipo que se encarga del backend; este repositorio solo deja la carpeta preparada.
