# NIDS: captura en vivo y clasificación con deep learning (Fase 1)

Fecha: 2026-11-30
Estado: aprobado por el usuario el 2026-11-30, con el cambio de quitar la detección de anomalías de la Fase 1

## Intención

Proyecto para una asignatura de deep learning. Se construye un sistema de detección de intrusiones en red (NIDS) que captura tráfico real, lo convierte en flujos con *features*, lo clasifica con modelos de deep learning y genera alertas.

La Fase 1 demuestra el pipeline completo de punta a punta: captura, extracción de *features*, modelo, alerta. El frontend y el resto del backend quedan para fases posteriores y dependen de que esta fase funcione.

Tipos de ataque objetivo: escaneo de puertos, DoS, DDoS, fuerza bruta. El tráfico inusual genérico (detección de anomalías) se retiró de la Fase 1 por el riesgo de falsos positivos.

## Objetivos

- Red propia en la que el PC actúa de AP y router, para ver todo el tráfico de los dispositivos conectados.
- Captura en vivo con nfstream y generación de *features* de flujo.
- Dataset de entrenamiento generado con la misma herramienta y configuración que la captura en vivo (CIC-IDS2017 reprocesado desde sus PCAP).
- Modelos: línea base clásica y clasificadores de deep learning, comparados entre sí.
- Alertas en vivo a consola y a archivo JSONL.
- Resultados evaluables y defendibles ante la asignatura (comparación contra la línea base, métricas por clase).

## No objetivos

- Frontend, panel web, base de datos de alertas, autenticación (fases posteriores).
- Bloqueo de tráfico (IPS). La topología lo permitiría, pero no se hace en esta fase.
- Modelos secuenciales (LSTM/GRU/Transformer). Posible extensión si sobra tiempo.
- Soporte de otros sistemas operativos o hardware de red.
- Rendimiento para redes grandes. El objetivo es una red doméstica o de laboratorio.

## Anti-objetivos (fracaso aunque "funcione")

- Que el modelo muestre excelentes métricas en el dataset y falle en vivo porque las *features* de entrenamiento y las de captura se calculan distinto.
- Resultados inflados por fuga de datos entre entrenamiento y prueba.
- Que la configuración de red rompa Docker, libvirt, Tailscale o la conexión normal del PC, o que no se pueda deshacer.
- Presentar solo accuracy en un dataset muy desbalanceado.

## Restricciones y entorno

Comprobado en el equipo:

- Linux, Python 3.13.7 del sistema, 12 núcleos, 15 GB de RAM, sin GPU NVIDIA. Entrenar con CPU.
- 257 GB de disco libres (suficiente para los PCAP de CIC-IDS2017, unos 50 GB).
- Wi-Fi `wlp0s20f3` soporta modo AP. Cable (adaptador USB) `enp0s20f0u1u2c2`.
- `hostapd`, `dnsmasq`, `nft` y `tcpdump` instalados. Tailscale, Docker y libvirt ya manipulan la red del equipo.
- El directorio no es un repositorio git (por eso este documento no está commiteado).
- El adaptador USB (`enp0s20f0u1u2c2`) está conectado al router del ISP y es hoy la salida a Internet del PC. Tras montar el AP seguirá siéndolo (WAN). Se pierde la conexión Wi-Fi actual del PC, porque `wlp0s20f3` pasa a ser AP.
- No hay un segundo equipo disponible para actuar de atacante. La validación en vivo usa un atacante local (ver Validación en vivo).
- Un cliente Wi-Fi que hable con otro cliente del mismo AP puede ser reenviado dentro de la radio sin pasar por la interfaz donde se captura. Ese tráfico cliente a cliente no está garantizado en la captura. Sí se captura todo lo que pasa por el PC (Internet, el propio PC como destino, el NAT).
- Hay que verificar la compatibilidad de nfstream y PyTorch con Python 3.13. Si no la hay, usar un entorno virtual con Python 3.11 o 3.12.
- El usuario no tiene experiencia previa en deep learning. Las decisiones técnicas de deep learning las toma el asistente, explicadas en lenguaje sencillo.

## Enfoques considerados

### Captura de tráfico
1. PC como AP y router (elegido): `wlp0s20f3` como AP, cable al router del ISP como WAN. Ve todo el tráfico de los clientes del AP y no exige acceso al router del ISP.
2. Switch con port mirroring: cobertura de toda la red cableada, requiere comprar hardware.
3. Bridge transparente de dos interfaces: sin doble NAT, requiere una segunda interfaz Ethernet.
4. Laboratorio virtual con VMs: reproducible y etiquetado, pero no cubre dispositivos reales. Útil como apoyo para generar ataques.
5. ARP spoofing: descartado por intrusivo y poco fiable.

### Origen de las *features*
- A. Entrenar con los CSV oficiales (CICFlowMeter) y capturar con un clon de CICFlowMeter.
- B. Reprocesar los PCAP de CIC-IDS2017 con nfstream (elegido). Misma extracción en entrenamiento y en vivo, a cambio de escribir el etiquetador y procesar los PCAP.
- C. Modelo base con CSV y migración posterior a B.

### Modelo
1. Solo clasificador multiclase.
2. Híbrido de clasificador y autoencoder. Retirado de la Fase 1 por el usuario: el autoencoder daría muchos falsos positivos con tráfico doméstico distinto al de CIC-IDS2017. Pasa a extensión futura.
   Elegido en su lugar: clasificador multiclase (opción 1), con Random Forest como línea base y varias arquitecturas de deep learning comparadas.
3. Modelo secuencial. Pospuesto.

## Diseño

### Componentes

1. **Red (AP/router).** `hostapd` crea el AP en `wlp0s20f3` y lo añade a un bridge `br-nids`, que es la interfaz LAN. `dnsmasq` da DHCP y DNS en `br-nids`, en una subred distinta a la del router ISP (propuesta: 192.168.50.0/24, ajustable). NAT con `nft` en una tabla propia, con `ip_forward` activo, hacia `enp0s20f0u1u2c2`. Sin `ap_isolate`. Un script levanta y otro desmonta la red y deshace todo cambio, con modo de prueba (dry-run). SSID y contraseña distintos de los del router ISP. El bridge permite además conectar un atacante local virtual (ver Validación en vivo). Los scripts los escribe el asistente y los ejecuta el usuario con `sudo`. El asistente no ejecuta `hostapd`, `dnsmasq` ni `nft` en el equipo.

2. **Captura y extracción.** nfstream sobre `br-nids` (antes del NAT, con las IPs reales de los clientes) con `statistics=True`. Emite un flujo al cerrarse por timeout de inactividad o de duración máxima. Esos timeouts determinan el retraso mínimo de las alertas, y deben ser idénticos en entrenamiento y en vivo.

3. **Dataset.** PCAP de CIC-IDS2017 procesados con nfstream y la misma configuración. Etiquetado de cada flujo con la tabla oficial de ataques (IP atacante, IP víctima, ventana horaria). Primera tanda: lunes (benigno), martes (fuerza bruta), miércoles (DoS), viernes (escaneo y DDoS). Ampliable. Se documentan las limitaciones conocidas del etiquetado de CIC-IDS2017.

4. **Modelos** (PyTorch, entrenamiento en CPU):
   - Línea base: Random Forest.
   - Clasificador: red densa con conexiones residuales. Una 1D-CNN se prueba como alternativa y se queda la que mejor rinda.
   - Lógica de decisión: se emite la clase predicha si su probabilidad supera un umbral de confianza. Los flujos con baja confianza no generan alerta de ataque y se registran aparte para análisis.

5. **Entrega al modelo en vivo.** Un solo proceso Python. Cola entre el extractor y el clasificador. El diseño permite separar el extractor y el modelo más adelante (por ejemplo con ZeroMQ o Redis) sin cambiar el modelo.

6. **Alertas.** Consola y archivo JSONL con marca de tiempo, IPs y puertos, clase y confianza. Es la interfaz que consumirá el backend futuro.

### Features y clases (decisiones del asistente)

- El modelo no usa IPs, puertos de origen, MACs, identificadores de flujo ni marcas de tiempo, para no aprender la topología de CIC-IDS2017. El puerto de destino se evalúa como experimento aparte (con y sin él).
- Clases del clasificador: Benigno, PortScan, DoS (Hulk, GoldenEye, slowloris y slowhttptest unidos), DDoS, FuerzaBruta (FTP-Patator y SSH-Patator unidos). Si DoS y DDoS no se distinguen con features por flujo, se fusionan y se documenta. Otros ataques de CIC-IDS2017 (web, infiltración, botnet) quedan fuera de la primera tanda.

### Evaluación

- Como cada tipo de ataque está en un día distinto, no se puede separar estrictamente por día. Se hace separación temporal dentro de cada día (el tramo inicial para entrenar y el final para probar, con un hueco entre ambos), nunca al azar, para evitar fugas de datos.
- Meta de calidad: macro-F1 de 0,90 o más en las clases conocidas. Es un objetivo, no un requisito bloqueante. Si no se alcanza, se documenta la causa (por ejemplo ruido de etiquetas de CIC-IDS2017).
- Falsos positivos: se mide cuántas alertas de ataque genera el sistema sobre tráfico benigno propio capturado en la red (navegación, vídeo, etc.). No bloquea la fase. El umbral de confianza del clasificador se ajusta con estos datos si existen.
- Métricas: macro-F1, precisión y recall por clase, matriz de confusión. Accuracy solo como dato secundario.
- Tratamiento del desbalance con pesos por clase.
- Comparación de todos los modelos contra el Random Forest.
- Prueba con tráfico benigno propio para estimar falsos positivos, porque el tráfico doméstico se parecerá poco al de CIC-IDS2017.
### Validación en vivo

No hay un segundo equipo, así que el atacante es local y virtual: una VM (libvirt ya está instalada) o un network namespace conectado al bridge `br-nids`, con nmap, hping3 e hydra. Ataca a un objetivo que haga pasar el tráfico por el PC y por la interfaz capturada: el propio PC con servicios de prueba, o un host de Internet bajo control del usuario. No se atacan equipos ajenos. Se comprueba que se generan las alertas esperadas. Además, el usuario puede conectar su móvil al AP como cliente benigno para generar tráfico real normal (navegación, vídeo). Atacar a un cliente Wi-Fi desde otro cliente Wi-Fi queda fuera, por la limitación de reenvío dentro de la radio.

### Decisiones tomadas por el asistente (no acordadas explícitamente)

- Python y PyTorch.
- Subred 192.168.50.0/24 y reglas `nft` en tabla propia.
- Alertas por consola y JSONL en esta fase.
- Orden de trabajo: red y captura, dataset, línea base, clasificador, validación en vivo.
- Días de CIC-IDS2017 de la primera tanda.
- Umbral de confianza: se fija experimentalmente.

## Lo que se deja al constructor

- Estructura de directorios y empaquetado.
- *Features* concretas que se conservan, y normalización.
- Arquitectura exacta, hiperparámetros y técnicas de entrenamiento.
- Valores de timeout de nfstream, mientras sean idénticos en entrenamiento y en vivo.
- Forma exacta del etiquetador de flujos.
- Gestión de dependencias y versión de Python.

## Criterios de éxito de la Fase 1

- El script de red crea el AP, un dispositivo se conecta, navega, y el tráfico aparece en la captura. El script de desmontaje deja la red como estaba.
- Los PCAP seleccionados se convierten en un dataset etiquetado.
- El clasificador supera al Random Forest, o se documenta con honestidad por qué no, y alcanza un macro-F1 razonable en el conjunto de prueba separado por día.
- En vivo, un escaneo de puertos y un ataque DoS lanzados desde el atacante local virtual generan las alertas correspondientes en el JSONL.

## Fase 1b (2026-12-01): correcciones tras la primera validación en vivo

Aprobado por el usuario el 2026-12-01 ("impleméntalos").

### Evidencia que motiva los cambios

- **ufw** del PC (política de entrada DROP, sin reglas para `br-nids`) descartaba todo lo que el atacante enviaba a 192.168.50.1. Reproducido offline con el mismo modelo: un escaneo SYN sin respuesta se clasifica como Benigno, un SYN de hping3 sin respuesta como PortScan, y una conexión TCP bloqueada (SYN + reintentos) como DoS. Coincide con lo observado en vivo. Con respuesta (SYN → RST), el escaneo se detecta en el 100 % de los flujos.
- **Separación por etiqueta**: FuerzaBruta tiene recall 0 en test porque FTP-Patator quedó entero en train y SSH-Patator entero en test. Macro-F1 de test 0,775.
- **Falsos positivos** (captura `movil.pcap`, 23 min de uso normal del móvil): 64 de 1.788 flujos (3,6 %, 2,7/min) marcados con confianza alta. Son sobre todo fragmentos de conexión sin SYN (cierres FIN/RST tras partir una conexión por el idle timeout), mDNS, IGMP e ICMP. El máximo de flujos marcados del móvil en un minuto fue 7 (23 en la sesión con ufw activo); los ataques generan cientos o miles.
- **Super-paquetes en CIC-IDS2017**: hay paquetes > 1.514 B (capturados con offloads activos) en el 85 % de los flujos DoS, el 99 % de los DDoS y el 12 % de los benignos. En vivo, con offloads apagados, no aparecen nunca.

### Decisiones

1. La separación temporal entrenamiento/prueba/validación se hace por **herramienta de ataque** (ventana del calendario), no por etiqueta: cada herramienta aparece en train y en test. El tráfico benigno se sigue separando por día.
2. **Filtro de alcance** idéntico en entrenamiento y en vivo: no se clasifican flujos IGMP ni con destino multicast o broadcast (255.255.255.255). Ninguna clase objetivo usa ese tráfico.
3. **Agregación de alertas**: una alerta es un conjunto de al menos `min_flows` flujos de la misma clase del mismo origen dentro de una ventana de `window_s` segundos (o hacia el mismo destino desde al menos 3 orígenes distintos). Las alertas por flujo se guardan aparte como detalle. `min_flows` se calibra para que `movil.pcap` dé 0 alertas agregadas y los ataques de test sigan detectándose.
4. **Tope de tamaño de paquete** opcional (`--cap-packet-size`): las features de tamaño de paquete se limitan a 1.514 B (desviación a 757 B) antes del preprocesado, igual en train y en vivo, y se guarda en el artefacto. Se entrena con y sin tope y se elige con una métrica de paridad: recall en test sobre flujos sin super-paquetes. (Sustituida en la fase de rigor: ver el apartado final).
5. El runbook comprueba ufw y abre `br-nids` antes de atacar.

`movil.pcap` es un conjunto de prueba de falsos positivos fijo; no se usa para entrenar.

### Criterios de éxito adicionales

- Recall de test mayor que 0 en todas las clases, informado también por herramienta de ataque.
- Reproducir `movil.pcap` con `nids.live` produce 0 alertas agregadas.
- En vivo, con ufw abierto: nmap produce una alerta agregada PortScan y slowhttptest una DoS.

## Fase 1c (2026-12-02): latencia Wi-Fi, orientación y fuerza bruta lenta

Aprobado por el usuario el 2026-12-02 ("implementa los cambios").

### Evidencia

- Un escaneo nmap contra el móvil (Wi-Fi) no genera alertas. El móvil responde a los SYN con 100–240 ms de retraso; los flujos PortScan de CIC-IDS2017 duran 0 ms (víctima por cable). Con el mismo escaneo sintético, `best_cap.pt` predice PortScan con RTT ≤ 1 ms y Benigno con RTT ≥ 20 ms.
- `br-nids` sí ve el tráfico entre equipos de la red (modo promiscuo); no hace falta una interfaz espejo.
- slowhttptest produjo una alerta DoS con origen 192.168.50.1: los trozos de conexión que empiezan con un paquete del servidor quedan con el servidor como origen.
- hydra produce ~13 flujos FuerzaBruta por minuto; nunca llega a 20 en 60 s.
- slowhttptest con `-i 10` produce conexiones enteras de ~118 s y 33 paquetes, que se clasifican como Benigno. Los flujos etiquetados como slowhttptest/slowloris en CIC-IDS2017 son trozos de 1–2 paquetes y 0 ms (el intervalo de envío del ataque original superaba el idle timeout de 15 s). Es una diferencia de dominio que el aumento de latencia no corrige.

### Decisiones

1. Aumento de datos de latencia en el entrenamiento (detalles en el plan de la Fase 1c), solo en train.
2. Orientación cliente/servidor de cada alerta por puerto efímero (≥ 32768).
3. Umbrales de agregación por clase; FuerzaBruta con ventana más larga y menos flujos.
4. La limitación de slow-DoS se documenta; su corrección (features por conexión de larga duración o agregadas por servidor) queda para la siguiente fase.

### Criterios de éxito

- El escaneo sintético con RTT de 20–240 ms se clasifica como PortScan con confianza alta.
- `movil.pcap` sigue dando 0 alertas agregadas; el test de CIC no empeora más de 0,02 de macro-F1.
- En `lab-ataques.pcap`, el escaneo al PC y hydra generan alertas agregadas con el atacante 192.168.50.200.

## Fase de rigor (2026-12-10)

Objetivo: que las cifras del modelo sean creíbles para la exposición. No cambia el detector en vivo.

### Decisiones

1. **Varias semillas.** Cada variante y modelo se entrena con las semillas 0, 1 y 2 (si hay tiempo, también 3 y 4). Se informa la media ± desviación entre semillas (desviación muestral). Una sola corrida puede salir mejor por azar.
2. **Elección por validación, con requisitos de despliegue fijados antes.** El test deja de usarse para elegir (un test que elige ya no es una estimación honesta).
   - Requisitos, sin mirar el test: tope de paquete (en vivo no hay super-paquetes), robustez al retraso de la víctima (un móvil por Wi-Fi tarda de 100 a 240 ms y la validación de CIC no tiene retraso) y coste de inferencia compatible con tiempo real en CPU (el detector tiene cola acotada y descarta flujos si el modelo no da abasto).
   - Entre los modelos que los cumplen, se elige por la macro-F1 de "validación sin super-paquetes", media de las semillas. Si la diferencia es menor que la desviación entre semillas, es un empate dentro del ruido.
   - El test se mira una sola vez, al final. `nids.results` implementa la regla (`--deploy-variants`, `--deploy-models`).
3. **Ablaciones de la red residual.** Se entrena `residual_mlp` sin una pieza cada vez (`--ablation sin_residual`, `sin_batchnorm`, `sin_dropout`, `sin_pesos`) para medir cuánto aporta cada una.
4. **FT-Transformer de tamaño parecido como comparación.** 48 dimensiones por token, 4 cabezas de atención y 3 bloques (62 933 parámetros frente a 58 629 de la red residual), con la tasa de aprendizaje y el decaimiento de pesos del artículo original. Es una comparación de arquitectura. No se despliega: en CPU es unas 93 veces más lento que la red residual.
5. **Gradientes integrados para interpretar** (`nids.explain`). Se comparan `best_cap` y `best_cap_lat` clase a clase. La atribución dice en qué medidas se apoya el modelo, no prueba causa.
6. **Entrenamiento opcional en GPU (WSL)** con `--device`. El detector en vivo y los tests siguen en CPU, igual que antes. Un entrenamiento sin opciones nuevas sigue dando los mismos archivos.

Resultados de la fase de rigor (3 semillas por modelo, CIC-IDS2017; media ± desviación; "ssp" = sin superpaquetes):
- Mejor en general por validación: Random Forest (variante `cap`), val ssp 0,872 ± 0,000, en empate con `base`; test ssp 0,866.
- Red desplegable elegida (requisitos de despliegue: tope de paquete, robustez al retraso y coste en CPU; el detector en vivo solo carga redes; ver la regla de elección en docs/dataset-howto.md, después validación): `residual_mlp` `cap_lat`, val ssp 0,861 ± 0,004; test macro-F1 0,988 ± 0,002, test ssp 0,862 ± 0,004.
- FT-Transformer `cap_lat`: val ssp 0,870 ± 0,012, en empate con `residual_mlp` dentro del ruido; test ssp 0,860 ± 0,004.
- Retraso fijo de la víctima (prueba E1b): con 100-240 ms, la red `cap_lat` detecta el 99 % del PortScan y el RF `cap_lat` el 42 % (igual con 5 y 10 copias aumentadas); sin aumento, las dos caen a alrededor del 1 %. La prueba usa el mismo tipo de cambio que el aumento, así que es optimista para los modelos con aumento; la comprobación de verdad fue la grabación sintética y el vivo.
- Ablaciones (validación ssp, diferencia media por semilla): sin pesos de clase −0,083 (DDoS ssp recall 0 en las 3 semillas); sin residual −0,032; sin dropout −0,012 y sin batchnorm −0,001, las dos sin diferencia clara.
- Tablas y figuras completas: `python -m nids.results` (salida `resultados.md`).

