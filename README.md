# NIDS: detector de intrusiones en red con deep learning

Proyecto de la asignatura de deep learning. El PC hace de punto de acceso Wi-Fi y de router para una pequeña red de laboratorio (`br-nids`, `192.168.50.0/24`). El programa captura el tráfico que pasa por esa red, lo agrupa en flujos (conversaciones entre dos equipos) con nfstream y los clasifica con redes neuronales de PyTorch en cinco clases: `Benigno`, `PortScan`, `DoS`, `DDoS` y `FuerzaBruta`. Las alertas se escriben en `alerts.jsonl`. Los modelos se entrenan con el dataset público CIC-IDS2017, en CPU.

## Instalación

```bash
uv sync
uv run pytest -v
```

## Guías

1. **Preparar el dataset**: [docs/dataset-howto.md](docs/dataset-howto.md). Descarga de los PCAP de CIC-IDS2017 y construcción de cada día con `uv run python -m nids.dataset build --day <día>`.
2. **Entrenar**: con los días ya construidos,

   ```bash
   uv run python -m nids.train --days monday tuesday wednesday friday
   ```

   Deja los informes y el mejor modelo (`best.pt`) en `artifacts/`. Si falta memoria, añade `--max-rows-per-class 300000` (más detalles en la guía del dataset, apartado "Entrenar").
3. **Validar en vivo**: [docs/runbook-live-validation.md](docs/runbook-live-validation.md). Levantar la red, lanzar ataques de prueba contra el propio PC y medir alertas y falsas alarmas.

## Seguridad

Los scripts de red (`scripts/net-up.sh`, `scripts/net-down.sh`, `scripts/attacker-ns.sh`) cambian la configuración de red del PC. Los ejecutas tú con `sudo`; antes puedes ver qué harían con `--dry-run`, que no cambia nada. `scripts/net-down.sh` deshace todo lo que hizo `net-up.sh`. Los ataques de prueba solo se lanzan desde el namespace `atk` contra tu propio PC, nunca contra equipos de terceros.

El diseño y el plan del proyecto están en `docs/superpowers/`.
