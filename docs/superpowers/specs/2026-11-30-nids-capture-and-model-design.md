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
