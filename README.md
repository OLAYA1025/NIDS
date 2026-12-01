# NIDS: detector de intrusiones en red con deep learning

Proyecto de la asignatura de deep learning. El PC hace de punto de acceso Wi-Fi y de router para una pequeña red de laboratorio (`br-nids`, `192.168.50.0/24`). El programa captura el tráfico que pasa por esa red, lo agrupa en flujos (conversaciones entre dos equipos) con nfstream y los clasifica con redes neuronales de PyTorch en cinco clases: `Benigno`, `PortScan`, `DoS`, `DDoS` y `FuerzaBruta`. Un ataque produce muchos flujos sospechosos en poco tiempo, así que el detector agrupa las alertas de cada flujo y escribe una alerta por ataque (alerta *agregada*) en `alerts.jsonl`; el detalle por flujo va a `alerts.flows.jsonl`. Los modelos se entrenan con el dataset público CIC-IDS2017, en CPU.

## Instalación

```bash
uv sync
uv run pytest -v
```

## Guías

1. **Preparar el dataset**: [docs/dataset-howto.md](docs/dataset-howto.md). Descarga de los PCAP de CIC-IDS2017 y construcción de cada día con `uv run python -m nids.dataset build --day <día>`.
2. **Entrenar**: con los días ya construidos, entrena con y sin tope de tamaño de paquete:

   ```bash
   uv run python -m nids.train
   uv run python -m nids.train --cap-packet-size
   ```

   El dataset tiene "super-paquetes" (varios paquetes unidos por la tarjeta de red al grabar, de más de 1514 bytes) que en vivo no aparecen. `--cap-packet-size` limita las medidas de tamaño de paquete a 1514 bytes para que el modelo no dependa de ellos. El primero deja `best.pt` y `report_comparison.md` en `artifacts/`; el segundo, `best_cap.pt` y `report_comparison_cap.md`. Para elegir, compara en los dos informes la tabla "Test sin super-paquetes (paridad con la captura en vivo)" y la de "Recall por herramienta de ataque". La separación entre entrenamiento y prueba es por tiempo y por herramienta de ataque, según `data/attack_schedule.yaml` (`--schedule` para otra ruta). Si falta memoria, añade `--max-rows-per-class 300000`. Más detalles en la guía del dataset, apartado "Entrenar".
3. **Validar en vivo**: [docs/runbook-live-validation.md](docs/runbook-live-validation.md). Levantar la red, abrir ufw a la LAN del laboratorio, lanzar ataques de prueba contra el propio PC y medir alertas y falsas alarmas, también de forma reproducible con la grabación `movil.pcap`.

   El modelo recomendado en vivo es `best_cap.pt` (tras la calibración con datos reales; la alerta agregada salta con 20 flujos de la misma clase en 60 segundos):

   ```bash
   sudo .venv/bin/python -m nids.live --source br-nids --model artifacts/best_cap.pt --alerts alerts.jsonl
   ```

   La alternativa sin tope de tamaño es `--model artifacts/best.pt`.

## Seguridad

Los scripts de red (`scripts/net-up.sh`, `scripts/net-down.sh`, `scripts/attacker-ns.sh`) cambian la configuración de red del PC. Los ejecutas tú con `sudo`; antes puedes ver qué harían con `--dry-run`, que no cambia nada. `scripts/net-down.sh` deshace todo lo que hizo `net-up.sh`. Los ataques de prueba solo se lanzan desde el namespace `atk` contra tu propio PC, nunca contra equipos de terceros.

El diseño y el plan del proyecto están en `docs/superpowers/`.
