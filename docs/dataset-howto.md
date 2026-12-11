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

Con los cuatro días construidos, entrena el modelo recomendado:

```bash
uv run python -m nids.train --cap-packet-size --augment-latency
```

Para comparar, puedes entrenar también las variantes anteriores, sin tope de tamaño de paquete y con él pero sin retraso simulado:

```bash
uv run python -m nids.train
uv run python -m nids.train --cap-packet-size
```

Sin `--days`, se usan los cuatro días (`monday tuesday wednesday friday`). El entrenamiento necesita el calendario de ataques `data/attack_schedule.yaml` para separar los datos por herramienta de ataque (ver "Cómo se separan entrenamiento y prueba"). Si está en otro sitio, indícalo con `--schedule RUTA`.

**Qué son los super-paquetes y por qué dos entrenamientos.** Una parte de CIC-IDS2017 se grabó con la tarjeta de red juntando varios paquetes en uno (los *offloads* del requisito 4 de [la guía de validación en vivo](runbook-live-validation.md)). Por eso el dataset tiene "super-paquetes" de más de 1514 bytes, el tamaño máximo de un paquete Ethernet normal: aparecen en el 85 % de los flujos DoS, el 99 % de los DDoS y el 12 % de los benignos. En vivo los offloads están apagados y esos paquetes no aparecen nunca. Un modelo podría aprender "paquete enorme = DoS" y luego fallar en vivo. Con `--cap-packet-size`, las *features* (las medidas de cada flujo que recibe el modelo) de tamaño de paquete se limitan a 1514 bytes (la desviación típica, a 757) antes de entrenar, y el modelo guardado aplica el mismo límite en vivo.

**Qué hace `--augment-latency`.** En CIC-IDS2017 las víctimas estaban por cable y contestaban en unos 0 ms; un móvil por Wi-Fi tarda de 100 a 240 ms. Sin esta opción el modelo aprendió "escaneo = flujo instantáneo" y no veía un escaneo contra el móvil. Con ella, en cada *época* (cada pasada completa por los datos de entrenamiento) se elige al azar más o menos la mitad de los flujos que tienen respuesta y se les suma un retraso simulado de 0,1 a 300 ms: se alargan la duración y los tiempos entre paquetes, y el resto de medidas no cambia. Es un *aumento de datos* (*data augmentation*, modificar los ejemplos de entrenamiento para que el modelo vea variantes que el dataset no tiene), aplicado como *aleatorización de dominio* (variar al azar lo que cambia entre el dataset y la red real). Solo se aplica al train; la validación y el test se quedan como están. Los resultados están en "Resultados de calibración" de [la guía de validación en vivo](runbook-live-validation.md).

Al empezar imprime dos tablas con cuántos flujos hay en train, validación y test: una por clase y otra por herramienta de ataque. Revísalas: cada clase y cada herramienta deberían tener flujos en las tres columnas. La **validación** es una parte del train, separada por tiempo, que sirve para elegir el mejor modelo sin mirar el test.

Si el entrenamiento se queda sin memoria (el PC se vuelve muy lento o el proceso muere con `Killed`), lo primero es limitar las filas por clase del train:

```bash
uv run python -m nids.train --max-rows-per-class 300000 --cap-packet-size --augment-latency
```

Esto toma como mucho 300 000 flujos de cada clase para entrenar (elegidos al azar con semilla fija). El test no se recorta, así que las métricas siguen midiéndose sobre todos los datos de prueba.

Los resultados quedan en `artifacts/`. Cada entrenamiento sobrescribe los ficheros de su variante:

| Sin tope | Con `--cap-packet-size` | Con `--cap-packet-size --augment-latency` (recomendado) | Qué es |
|---|---|---|---|
| `report_comparison.md` | `report_comparison_cap.md` | `report_comparison_cap_lat.md` | Informe con la comparación de modelos |
| `report_<modelo>.json` | `report_<modelo>_cap.json` | `report_<modelo>_cap_lat.json` | Métricas detalladas de cada modelo |
| `best.pt` | `best_cap.pt` | `best_cap_lat.pt` | La mejor red, lista para `nids.live` |

### Cómo leer el informe y elegir el modelo

`report_comparison.md` (y su versión `_cap`) tiene estas tablas:

- **Comparación de modelos**: para cada modelo, la *macro-F1* (la media de la F1 de las cinco clases; la F1 de una clase combina cuántos de sus flujos se detectan y cuántas de sus alertas son correctas, y vale 1 si es perfecta) y el *recall* por clase (la fracción de flujos de esa clase que el modelo acierta). La *accuracy* (aciertos totales) sola engaña, porque casi todo el tráfico es benigno.
- **Recall por herramienta de ataque**: el recall separado por herramienta (por ejemplo, `FTP-Patator` y `SSH-Patator` dentro de `FuerzaBruta`). Sirve para ver si una clase va bien solo porque una herramienta domina.
- **Test sin super-paquetes (paridad con la captura en vivo)**: las mismas métricas, pero solo con los flujos de test que no tienen ningún paquete de más de 1514 bytes, que son los únicos que se parecen a lo que se ve en vivo.
- **Validación sin super-paquetes**: lo mismo, pero sobre la validación (clave `val_sin_superpaquetes` del `report_*.json`). Es la tabla que se usa para elegir (ver más abajo).
- Una matriz de confusión por modelo (qué clase real se confunde con cuál).

El test no lleva retraso simulado, así que no mide la mejora en redes lentas. En él, la macro-F1 de `best_cap_lat.pt` es 0,985 en el test completo (0,988 con `best_cap.pt`) y 0,856 en el test sin super-paquetes (0,840 con `best_cap.pt`). La mejora con retrasos se mide aparte, con el escaneo sintético de la guía de validación. Para elegir entre las variantes y los modelos, ya no se usa esta tabla de test. Mira el apartado "Cómo elegir la variante y el modelo" de más abajo.

### Opciones para el rigor: GPU, semillas, ablaciones y FT-Transformer

Estas opciones son nuevas. Sin ellas, `nids.train` hace lo mismo que antes y escribe los mismos archivos.

- `--device {auto,cpu,cuda}`: dónde se entrenan las redes. `auto` usa la GPU (`cuda`) si hay una y, si no, la CPU. Solo cambia el entrenamiento: el detector en vivo sigue en CPU. Si pides `cuda` y no hay GPU, da un error claro.
- `--lr` y `--weight-decay`: la *tasa de aprendizaje* (cuánto se mueven los pesos de la red en cada paso) y el *decaimiento de pesos* (una penalización que evita pesos demasiado grandes). Sin ellas se usan los valores de cada red (`ARCH_DEFAULTS` en `train.py`).
- `--ablation {ninguna,sin_residual,sin_batchnorm,sin_dropout,sin_pesos}`: una *ablación* es quitar una pieza del modelo para ver cuánto aportaba. `sin_residual` quita los atajos de la red residual, `sin_batchnorm` quita la normalización por lotes, `sin_dropout` apaga el dropout (que apaga neuronas al azar al entrenar) y `sin_pesos` entrena sin dar más peso a las clases poco frecuentes. Las tres primeras solo afectan a `residual_mlp`; `sin_pesos` afecta a todas las redes; el Random Forest no cambia. Los archivos de una ablación llevan el sufijo `_abl-<valor>`, así no pisan a los normales.
- `--models ft_transformer`: añade el *FT-Transformer*, una red que convierte cada medida del flujo en un *token* (un vector corto, como si fuera una palabra) y deja que *la atención* (un mecanismo que calcula cuánto debe mirar cada token a los demás) los combine. Tiene un tamaño parecido a la red residual (62 933 parámetros frente a 58 629), así la comparación es de arquitectura. No se entrena por defecto: hay que pedirlo. Es unas 93 veces más lento que `residual_mlp` en CPU, así que se usa como comparación y no en vivo. Para entrenarlo conviene la GPU.

**Varias semillas.** La *semilla* es el número que fija todo lo que depende del azar (pesos iniciales, orden de los datos, aumento de latencia, submuestreo). Una sola corrida puede salir mejor o peor por suerte. Por eso se repite con semillas distintas y se informa la media con su desviación (media ± desviación). Cada semilla va a su propia carpeta:

```bash
for N in 0 1 2; do
  uv run python -m nids.train --cap-packet-size --augment-latency --max-rows-per-class 300000 \
    --seed $N --out artifacts/runs/cap_lat/s$N
done
```

Haz lo mismo para las otras variantes (`artifacts/runs/base/s$N`, `artifacts/runs/cap/s$N`) y para cada ablación (por ejemplo, `--ablation sin_residual --models residual_mlp`). Después junta todo:

```bash
uv run python -m nids.results --runs artifacts/runs --out resultados
```

`nids.results` busca los `report_*.json` dentro de `--runs` (en todas las subcarpetas) y escribe en `--out`: `resultados.md` (tablas y explicaciones), `resumen.csv` y las figuras (`curvas_aprendizaje.png`, `comparacion_modelos.png` y, si hay ablaciones, `ablacion.png`). Sus opciones `--deploy-variants` (por defecto `cap_lat`) y `--deploy-models` (por defecto `residual_mlp,cnn1d`) fijan los requisitos de despliegue de la regla de elección (ver abajo).

Resultados de la fase de rigor (3 semillas por modelo, CIC-IDS2017; media ± desviación; "ssp" = sin superpaquetes):
- Mejor en general por validación: Random Forest (variante `cap`), val ssp 0,872 ± 0,000, en empate con `base`; test ssp 0,866.
- Red desplegable elegida (requisitos de despliegue: tope de paquete, robustez al retraso y coste en CPU; el detector en vivo solo carga redes; ver la regla de elección en docs/dataset-howto.md, después validación): `residual_mlp` `cap_lat`, val ssp 0,861 ± 0,004; test macro-F1 0,988 ± 0,002, test ssp 0,862 ± 0,004.
- FT-Transformer `cap_lat`: val ssp 0,870 ± 0,012, en empate con `residual_mlp` dentro del ruido; test ssp 0,860 ± 0,004.
- Retraso fijo de la víctima (prueba E1b): con 100-240 ms, la red `cap_lat` detecta el 99 % del PortScan y el RF `cap_lat` el 42 % (igual con 5 y 10 copias aumentadas); sin aumento, las dos caen a alrededor del 1 %. La prueba usa el mismo tipo de cambio que el aumento, así que es optimista para los modelos con aumento; la comprobación de verdad fue la grabación sintética y el vivo.
- Ablaciones (validación ssp, diferencia media por semilla): sin pesos de clase −0,083 (DDoS ssp recall 0 en las 3 semillas); sin residual −0,032; sin dropout −0,012 y sin batchnorm −0,001, las dos sin diferencia clara.
- Tablas y figuras completas: `python -m nids.results` (salida `resultados.md`).

Para ver qué medidas usa cada modelo para decidir, está `nids.explain`, que calcula *gradientes integrados* (para cada flujo, cuánto empuja cada medida la salida del modelo hacia una clase, comparando el flujo con un flujo "neutro"). Por ejemplo, para comparar el modelo sin y con retraso simulado:

```bash
uv run python -m nids.explain --model artifacts/best_cap.pt --compare artifacts/best_cap_lat.pt \
  --split val --per-class 1000 --seed 0 --steps 128 --out explicacion
```

Usa la validación por defecto (`--split val`), para no gastar el test. Escribe en `explicacion/` las tablas de atribuciones, las gráficas por clase y `explicacion.md`. Es una explicación aproximada de lo que hace el modelo, no una prueba de causa.

### Cómo elegir la variante y el modelo

La regla anterior elegía la variante con la mejor macro-F1 en "Test sin super-paquetes". Se cambió porque un test que sirve para elegir deja de ser una estimación honesta: el resultado elegido queda inflado por haber sido el mejor justo en ese test. Ahora:

1. **Primero se fijan los requisitos de despliegue, sin mirar el test.** Salen de la validación en vivo y del diseño del detector:
   - tope de tamaño de paquete (`--cap-packet-size`), porque en vivo no hay super-paquetes;
   - robustez al retraso de la víctima (`--augment-latency`), porque un móvil por Wi-Fi tarda de 100 a 240 ms y la validación de CIC-IDS2017 no tiene retraso;
   - coste de inferencia compatible con tiempo real en CPU (por eso el FT-Transformer no se despliega).
2. **Entre los modelos que cumplen los requisitos, se elige por "Validación sin super-paquetes"** (`val_sin_superpaquetes`), con la media de varias semillas. Si la diferencia entre dos candidatos es menor que la desviación entre semillas, es un **empate** y no hay ganador.
3. **El test se mira una sola vez, al final**, para informar el resultado del modelo ya elegido. No se usa para elegir época, modelo ni variante.

`nids.results` aplica esta regla y escribe la elección en `resultados.md`. Como siempre, mira también que en "Recall por herramienta de ataque" ninguna herramienta quede cerca de 0.

## Cómo se separan entrenamiento y prueba

El entrenamiento llama a `nids.dataset.load_splits`, que separa cada día en una parte de entrenamiento (train, con la que aprende el modelo) y otra de prueba (test, con la que se mide si generaliza). La separación es **por tiempo, nunca al azar**: dentro de cada grupo de cada día, el primer 70 % de los flujos (por hora de inicio) va a train y el resto a test. Los flujos de los 2 minutos anteriores al corte se descartan, para que trozos de la misma conversación no queden a los dos lados. Separar al azar mezclaría flujos casi idénticos en train y test y daría resultados demasiado optimistas.

Nota sobre `PortScan`. El corte se pone en el 70 % de los *flujos* de cada herramienta y luego se descartan 120 segundos de hueco. `nmap` genera miles de flujos por segundo, así que esos 120 segundos se tragan casi todo el escaneo que debía ir a train. Cifras reales: de 160.387 flujos `PortScan`, 390 van a train, 8.904 a validación y 48.126 a test; el 64 % se descarta. La detección no sufre (recall de 0,998 en test), pero el modelo aprende `PortScan` con pocos ejemplos. El arreglo previsto para la siguiente fase es medir el corte por duración en tiempo, o ajustar el hueco al ritmo de flujos de cada herramienta.

Cada grupo es una **herramienta de ataque** según el calendario (por ejemplo, `FTP-Patator` o `SSH-Patator`), y el tráfico benigno es otro grupo. El corte se hace por herramienta, y no uno por día ni uno por clase, porque cada herramienta ocupa una franja horaria concreta. Con un corte por clase, el martes todo `FTP-Patator` (por la mañana) quedaba en train y todo `SSH-Patator` (por la tarde) en test, y el recall de `FuerzaBruta` en test era 0. Ahora cada herramienta aparece en train y en test. Un grupo con menos de 2 flujos en un día va entero a train.

Antes de separar se quitan los flujos fuera de alcance: IGMP y los que van a una dirección multicast o al broadcast `255.255.255.255`. Es el mismo filtro que aplica el detector en vivo.

Después, el entrenamiento separa la parte de train de cada día otra vez por tiempo (85 % para entrenar y 15 % para validación), también día a día y por herramienta. Así la validación tiene tráfico benigno de todos los días y no solo del último.

## Limitaciones conocidas de las etiquetas

Engelen et al. (2021) revisaron este dataset y encontraron problemas que también nos afectan:

- **DoS Hulk domina la clase `DoS`.** Hulk produce unos 158 000 flujos, frente a unos pocos miles de las otras herramientas DoS (slowloris, Slowhttptest, GoldenEye). Además, por un fallo de la herramienta, buena parte de ese ataque fue poco efectivo. El modelo verá sobre todo flujos de Hulk como ejemplo de DoS.
- **No filtramos los intentos fallidos.** Engelen marca como "Attempted" los flujos de ataque TCP sin datos en la ida (por ejemplo, conexiones que no llegaron a enviar nada) y los pasa a benignos. Nosotros no aplicamos ese filtro: todo flujo entre atacante y víctima en la ventana del ataque se etiqueta como ataque. Eso puede meter algo de ruido en las clases de ataque.
- **Los ataques DoS lentos del dataset son trozos de conexión.** En slowloris y Slowhttptest, el ataque original enviaba cada cabecera tras más de 15 segundos, el *idle timeout* con el que cerramos los flujos. Por eso cada conexión lenta queda cortada en trozos de 1 o 2 paquetes y 0 ms, y esos trozos son los flujos etiquetados como ataque. En nuestro laboratorio, `slowhttptest -i 10` envía cada 10 segundos y la conexión llega entera (unos 118 segundos y 33 paquetes), así que el modelo la ve como tráfico normal. Lo que dispara la alerta son las conexiones cortas que el ataque abre y cierra, y esas se parecen mucho a una fuerza bruta: muchas conexiones cortas de un mismo equipo contra un mismo servicio.
- **En vivo, `slowhttptest` se detecta pero la clase sale `FuerzaBruta` o `DoS`.** En la última prueba en vivo se detectó como ataque, con el atacante y el objetivo correctos, unos 10 segundos después de empezar, pero como `FuerzaBruta` (115 flujos con confianza de 0,91 a 0,97) y solo 17 flujos como `DoS`, por debajo del umbral de 20. En la sesión anterior fue al revés (23 flujos `DoS` y 71 `FuerzaBruta` de confianza baja). El modelo solo conoce el DoS lento tal como aparece en CIC-IDS2017. Arreglo previsto para una fase posterior: *ajuste fino* (*fine-tuning*, una forma de *transfer learning*: seguir entrenando el modelo ya entrenado con pocos datos nuevos) con sesiones etiquetadas de nuestro propio laboratorio, con unas sesiones para entrenar y otras distintas para evaluar.
- **No hay inundación SYN.** El dataset no tiene un ataque de inundación SYN etiquetado, así que una inundación con `hping3 -S` sale como `PortScan`, la clase más parecida.
- Las ventanas horarias son las afinadas por Engelen et al., no las oficiales, porque las oficiales no reproducen los recuentos originales. Siguen siendo aproximadas.

Fuentes: página oficial del dataset (https://www.unb.ca/cic/datasets/ids-2017.html) y Engelen, Rimmer y Joosen, "Troubleshooting an Intrusion Detection Dataset: the CICIDS2017 Case Study", WTMC 2021 (https://intrusion-detection.distrinet-research.be/WTMC2021/extended_doc.html).
