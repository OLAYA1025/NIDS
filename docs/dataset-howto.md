# Cómo preparar el dataset CIC-IDS2017

Esta guía explica cómo descargar los datos de entrenamiento y convertirlos en los archivos que usa el modelo. Los pasos de descarga y construcción los haces tú: los agentes no descargan datos sin tu permiso.

## Qué es CIC-IDS2017

CIC-IDS2017 es un dataset público del Canadian Institute for Cybersecurity (Universidad de New Brunswick, Canadá). En julio de 2017 montaron una red de laboratorio, generaron tráfico normal de usuarios durante cinco días y lanzaron ataques reales a horas conocidas. Grabaron todo el tráfico en archivos PCAP, uno por día.

Un PCAP es una grabación de todos los paquetes que pasaron por la red. Nosotros lo pasamos por nfstream (el mismo programa que se usa en vivo), que agrupa los paquetes en **flujos** (una conversación entre dos equipos, con estadísticas como duración, número de paquetes o bytes). Después cada flujo recibe una **etiqueta** (la clase correcta: `Benigno`, `PortScan`, `DoS`, `DDoS` o `FuerzaBruta`) según la tabla de horarios de ataques de `data/attack_schedule.yaml`. El modelo aprende a partir de esos flujos etiquetados.

Usamos cuatro días. El jueves (ataques web e infiltración) queda fuera de la Fase 1.

| Día | Archivo esperado | Tamaño | Clase de ataque que debe aparecer |
|---|---|---|---|
| Lunes 3/7/2017 | `Monday-WorkingHours.pcap` | 11 GB | ninguna, solo `Benigno` |
| Martes 4/7/2017 | `Tuesday-WorkingHours.pcap` | 11 GB | `FuerzaBruta` (FTP y SSH) |
| Miércoles 5/7/2017 | `Wednesday-WorkingHours.pcap` | 13 GB | `DoS` |
| Viernes 7/7/2017 | `Friday-WorkingHours.pcap` | 8,3 GB | `PortScan` y `DDoS` |

En total son unos 43 GB. Hace falta ese espacio en disco más unos pocos GB para los archivos procesados.

## 1. Descargar los PCAP

1. Abre https://www.unb.ca/cic/datasets/ids-2017.html y pulsa el enlace de descarga del dataset. Te pedirá rellenar un formulario de registro (nombre, correo, institución). Tras enviarlo te da acceso a la carpeta de descarga.
2. Dentro de esa carpeta busca los PCAP (suelen estar en una subcarpeta `PCAPs`). Descarga solo los cuatro días de la tabla. No hace falta el jueves ni los ZIP de CSV (`GeneratedLabelledFlows.zip`, `MachineLearningCSV.zip`): nosotros generamos los flujos desde el PCAP.
3. Guárdalos en la carpeta `data/raw/` del proyecto (créala si no existe). Esta carpeta está fuera de git.

Los nombres exactos de los archivos en el servidor no están confirmados. Si alguno se llama distinto, no lo renombres a ciegas: usa la opción `--pcap RUTA` del paso 2.

Comprobación: `ls -lh data/raw/` debe mostrar los cuatro archivos con tamaños parecidos a los de la tabla.

## 2. Construir cada día

Desde la raíz del proyecto, un día cada vez. **Empieza por el lunes**, porque sirve para comprobar la zona horaria (paso 3):

```bash
uv run python -m nids.dataset build --day monday
uv run python -m nids.dataset build --day tuesday
uv run python -m nids.dataset build --day wednesday
uv run python -m nids.dataset build --day friday
```

Si un archivo tiene otro nombre:

```bash
uv run python -m nids.dataset build --day tuesday --pcap data/raw/OtroNombre.pcap
```

Cada día tarda bastante (del orden de decenas de minutos a más de una hora en CPU, según el equipo), porque nfstream recorre todos los paquetes. El PCAP se procesa por bloques de 100 000 flujos, así que no necesita cargar el día entero en memoria. El resultado va a `data/processed/<día>.parquet`. Los flujos de ataques fuera de alcance (Heartbleed, Botnet) se descartan al construir.

Al terminar se imprime un resumen, por ejemplo:

```
data/processed/monday.parquet: 500000 flujos
  Benigno      500000
  PortScan     0
  DoS          0
  DDoS         0
  FuerzaBruta  0
  primer flujo: 2017-07-03 12:0x:xx UTC | 2017-07-03 09:0x:xx America/Moncton
  último flujo: ...
```

Para volver a ver el resumen sin reconstruir:

```bash
uv run python -m nids.dataset stats --day monday
```

## 3. Comprobar la zona horaria (lunes)

Los horarios de ataques están en hora local del laboratorio (New Brunswick, en julio UTC−3, zona `America/Moncton`). Los tiempos del PCAP están en UTC. Si esto no cuadrara, las etiquetas caerían en horas equivocadas.

En el resumen del lunes, el **primer flujo debe empezar cerca de las 09:00 en `America/Moncton`**, que son las 12:00 UTC del 3 de julio de 2017. Si ves otra hora (por ejemplo, 3 o 5 horas de diferencia), para y avisa antes de construir los demás días.

## 4. Comprobar las clases de cada día

En el resumen de cada día, la clase de ataque de la tabla del principio debe tener **más de 0 flujos**:

- Lunes: solo `Benigno`; el resto, 0.
- Martes: `FuerzaBruta` > 0.
- Miércoles: `DoS` > 0.
- Viernes: `PortScan` > 0 y `DDoS` > 0.

Si una clase sale con 0 flujos:

1. Revisa la hora del primer flujo (paso 3). Un desfase de zona horaria mueve todas las ventanas de ataque.
2. Comprueba que el PCAP es del día correcto (la fecha del primer flujo debe coincidir con la de la tabla). Un archivo mal nombrado da 0 ataques.
3. Si las dos cosas están bien, guarda la salida del resumen y avisa: puede que haya que revisar las IPs o las ventanas de `data/attack_schedule.yaml`.

## 5. Entrenar

Con los cuatro días construidos:

```bash
uv run python -m nids.train --days monday tuesday wednesday friday
```

Al empezar imprime una tabla con cuántos flujos de cada clase hay en train, validación y test. Revísala: cada clase de ataque debería tener flujos en las tres columnas. La **validación** es una parte del train, separada por tiempo dentro de cada día, que sirve para elegir el mejor modelo sin mirar el test.

Si el entrenamiento se queda sin memoria (el PC se vuelve muy lento o el proceso muere con `Killed`), lo primero es limitar las filas por clase del train:

```bash
uv run python -m nids.train --days monday tuesday wednesday friday --max-rows-per-class 300000
```

Esto toma como mucho 300 000 flujos de cada clase para entrenar (elegidos al azar con semilla fija). El test no se recorta, así que las métricas siguen midiéndose sobre todos los datos de prueba.

Los resultados quedan en `artifacts/` (`report_comparison.md`, un `report_<modelo>.json` por modelo y `best.pt`). Cada entrenamiento sobrescribe esos ficheros.

## Cómo se separan entrenamiento y prueba

Más adelante el entrenamiento llama a `nids.dataset.load_splits`, que separa cada día en una parte de entrenamiento (train, con la que aprende el modelo) y otra de prueba (test, con la que se mide si generaliza). La separación es **por tiempo, nunca al azar**: dentro de cada clase de cada día, el primer 70 % de los flujos (por hora de inicio) va a train y el resto a test. Los flujos de los 2 minutos anteriores al corte se descartan, para que trozos de la misma conversación no queden a los dos lados. Separar al azar mezclaría flujos casi idénticos en train y test y daría resultados demasiado optimistas.

El corte se hace por clase y no uno por día porque cada ataque ocupa una franja horaria concreta: con un solo corte, todo el DoS del miércoles podría quedar en train y nada en test. Una clase con menos de 2 flujos en un día va entera a train.

Después, el entrenamiento separa la parte de train de cada día otra vez por tiempo (85 % para entrenar y 15 % para validación), también día a día. Así la validación tiene tráfico benigno de todos los días y no solo del último.

## Limitaciones conocidas de las etiquetas

Engelen et al. (2021) revisaron este dataset y encontraron problemas que también nos afectan:

- **DoS Hulk domina la clase `DoS`.** Hulk produce unos 158 000 flujos, frente a unos pocos miles de las otras herramientas DoS (slowloris, Slowhttptest, GoldenEye). Además, por un fallo de la herramienta, buena parte de ese ataque fue poco efectivo. El modelo verá sobre todo flujos de Hulk como ejemplo de DoS.
- **No filtramos los intentos fallidos.** Engelen marca como "Attempted" los flujos de ataque TCP sin datos en la ida (por ejemplo, conexiones que no llegaron a enviar nada) y los pasa a benignos. Nosotros no aplicamos ese filtro: todo flujo entre atacante y víctima en la ventana del ataque se etiqueta como ataque. Eso puede meter algo de ruido en las clases de ataque.
- Las ventanas horarias son las afinadas por Engelen et al., no las oficiales, porque las oficiales no reproducen los recuentos originales. Siguen siendo aproximadas.

Fuentes: página oficial del dataset (https://www.unb.ca/cic/datasets/ids-2017.html) y Engelen, Rimmer y Joosen, "Troubleshooting an Intrusion Detection Dataset: the CICIDS2017 Case Study", WTMC 2021 (https://intrusion-detection.distrinet-research.be/WTMC2021/extended_doc.html).
