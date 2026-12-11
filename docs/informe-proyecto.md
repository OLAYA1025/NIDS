# Detector de intrusiones en red con deep learning: informe técnico

Asignatura de Deep Learning, Universidad Nacional de Colombia, 2026-2. Autores: Daniel Felipe Garzon Acosta, Luis Alejandro Martinez Ramirez, David Villa Alzate, Jeronimo Olaya Saldarriaga, Angel Efrain Pimienta Duran. Versión del 11 de diciembre de 2026.

## 0. Resumen

Construimos un NIDS que clasifica el tráfico de una red de laboratorio en cinco clases: `Benigno`, `PortScan`, `DoS`, `DDoS` y `FuerzaBruta`. Un PC con Linux hace de punto de acceso Wi-Fi y router, agrupa los paquetes en flujos con nfstream y los clasifica con una red densa residual entrenada con CIC-IDS2017; si muchos flujos sospechosos coinciden, escribe una alerta. Comparamos cuatro modelos con tres semillas cada uno. El Random Forest gana la métrica del dataset por unas 0,01, pero con una víctima que tarda de 100 a 240 ms solo detecta el 42-43 % de un escaneo; la red entrenada con retraso simulado, el 99 %. Es el hilo del proyecto: el dataset tiene atajos que su test no revela y el vivo sí. Del lado de seguridad, el laboratorio es aislado y reversible, los ataques van solo contra equipos propios y la agregación convierte miles de flujos en una alerta por ataque.

| Cifra clave | Valor |
|---|---|
| Flujos de CIC-IDS2017 | 1.871.659 (75 % benignos, 0,4 % fuerza bruta) |
| Macro-F1 de la receta desplegada, test sin superpaquetes | 0,862 ± 0,004 (media de 3 semillas; la semilla desplegada, 0,863) |
| Escaneo detectado con víctima a 100-240 ms | red 99 %, Random Forest 42-43 % |
| Coste en CPU del FT-Transformer | 93 veces el de la red desplegada |
| Falsas alarmas agregadas con un móvil real | 0 |

## 1. Introducción y objetivo

### 1.1 Qué es un NIDS

Un **NIDS** (*Network Intrusion Detection System*, sistema de detección de intrusiones en red) vigila el tráfico de una red y avisa cuando ve un ataque. No es un **cortafuegos** (*firewall*). El cortafuegos decide qué tráfico pasa según reglas de direcciones, puertos y estado de la conexión, pero no juzga lo que circula por las puertas que deja abiertas. Mil intentos de contraseña contra un SSH abierto son tráfico permitido; el NIDS lo observa y avisa. El nuestro solo detecta: bloquear (un IPS, sistema de prevención) quedó fuera, aunque la topología lo permitiría.

Hay dos formas de detectar:

| | Por firmas (reglas) | Por aprendizaje (este proyecto) |
|---|---|---|
| Cómo decide | Patrones escritos por expertos (Snort, Suricata) | Patrones aprendidos de datos etiquetados |
| Fuerte en | Ataques conocidos con huella simple; fácil de explicar | Combinaciones de muchas medidas que nadie escribiría a mano; se reentrena si cambia el entorno |
| Débil en | Variantes nuevas; mantener las reglas a mano | Hereda los sesgos del dataset; solo conoce sus clases; hay que interpretarlo |

Para un escaneo bastaría una regla ("un SYN de ida, un RST de vuelta"), pero un DoS lento se distingue de una descarga lenta por combinaciones de duración, bytes, tiempos y banderas. Además, el modelo no mira el contenido de los paquetes, que suele ir cifrado.

**Objetivo:** demostrar la cadena completa (captura, *features*, modelo y alerta) en una red real, con cifras defendibles: comparadas con una línea base, con varias semillas, sin fuga de datos y comprobadas en vivo.

### 1.2 Los ataques, a bajo nivel

Una conexión TCP se abre con un saludo de tres pasos: SYN (quiero conectar), SYN/ACK (acepto) y ACK. RST corta o rechaza, y PSH marca un paquete con datos que deben entregarse ya.

| Clase | Cómo funciona | Huella en los flujos | En CIC-IDS2017 | En el laboratorio |
|---|---|---|---|---|
| `PortScan` | Un SYN a cada puerto: si está abierto, responde SYN/ACK y el escáner corta sin completar el saludo; si está cerrado, responde RST | Miles de flujos casi idénticos de 2 paquetes | nmap | `nmap -sS`, puertos 1-1000 |
| `DoS` | Agotar un servidor. Hulk y GoldenEye lo inundan de peticiones HTTP; slowloris y slowhttptest abren cientos de conexiones y las mantienen con peticiones a medio enviar hasta llenar su cupo | Muchas conexiones HTTP, rápidas y llenas o lentas y largas | Hulk, GoldenEye, slowloris, Slowhttptest | `slowhttptest`: 500 conexiones que envían cabeceras muy despacio durante unos 2 minutos |
| `DDoS` | La misma saturación desde muchos equipos a la vez | Flujos HTTP de unos 13 paquetes y 12 KB | LOIT | No se probó |
| `FuerzaBruta` | Probar contraseñas una tras otra; cada intento es una conexión con un paquete PSH que lleva las credenciales | Muchas conexiones al mismo servicio (puerto 21 o 22) | FTP-Patator, SSH-Patator | `hydra`: 200 contraseñas, 4 en paralelo, contra un SSH de prueba con un usuario inexistente |

La **inundación SYN** manda SYN sin completar nunca el saludo y deja **conexiones a medio abrir** que ocupan la tabla del servidor. No está en CIC-IDS2017; se lanzó con `hping3` a ritmo controlado (20.000 SYN, uno por milisegundo) como prueba de contraste, y sale como `PortScan`.

`Benigno` es todo lo demás. Quedan fuera los ataques web, la infiltración, la botnet y la detección de anomalías. El sistema es de **conjunto cerrado**: solo conoce estas cinco clases y siempre elige una.

## 2. Arquitectura del sistema

```mermaid
flowchart LR
    L["Laboratorio: el PC hace de AP Wi-Fi y router<br/>192.168.50.0/24"] --> C["Captura<br/>br-nids o PCAP"]
    C --> N["nfstream<br/>paquetes a flujos, 59 features"]
    N --> Q["Cola acotada<br/>10.000 flujos"]
    Q --> M["Modelo<br/>ResidualMLP en CPU"]
    M --> U{"Umbral de<br/>confianza 0,8"}
    U -- "por debajo" --> B["alerts.lowconf.jsonl"]
    U -- "ataque con 0,8 o más" --> A["Agregador<br/>muchos flujos iguales<br/>en una ventana"]
    A --> J["JSONL<br/>alerts.jsonl y detalle por flujo"]
    J --> P["Panel web<br/>Fase 2"]
```

1. **Laboratorio** (2.1). Todo el tráfico de los equipos conectados pasa por el PC.
2. **Flujos.** nfstream escucha el puente o lee un **PCAP** (grabación de paquetes) con el mismo código. Un **flujo** son los paquetes de una conversación (mismas IPs, puertos y protocolo, en los dos sentidos). Se cierra tras 15 s sin paquetes o a los 120 s de duración, y solo entonces se clasifica: el detector ve cada flujo unos segundos después de que termine.
3. **Cola acotada.** Si el modelo no da abasto, se descartan flujos y se cuentan, en vez de agotar la memoria.
4. **Umbral.** Si gana una clase de ataque con probabilidad de 0,8 o más, el flujo es una *alerta de flujo*.
5. **Agregación** (2.2). Muchos flujos iguales en poco tiempo dan una sola alerta por ataque.

La extracción de *features* es una sola función, igual al entrenar y en vivo, y el modelo no carga si sus columnas no coinciden con las del extractor. Así se evita el ***train/serve skew***: calcular la entrada distinto al entrenar y al usar.

### 2.1 El laboratorio

`scripts/net-up.sh` convierte el PC en punto de acceso y router:

- **hostapd** crea la red Wi-Fi y la une al puente `br-nids`, la LAN del laboratorio (`192.168.50.0/24`).
- **dnsmasq** da direcciones (DHCP) y DNS solo en ese puente y registra las consultas. El DNS sin cifrar que va a otros servidores se redirige a él.
- **nftables**, en una tabla propia (`inet nids`), hace el NAT hacia Internet y solo deja entrar desde Internet las respuestas a conexiones ya establecidas.
- Se desactivan las optimizaciones de la tarjeta (*offloads*) que juntan paquetes, para que la captura vea los paquetes reales y no superpaquetes (3.3).

El montaje nunca toca las reglas de otros servicios (Docker, libvirt, Tailscale) ni usa iptables. Es idempotente (repetirlo no rompe nada), tiene modo de prueba (`--dry-run`) y `scripts/net-down.sh` lo deshace todo, también de forma automática si un paso falla.

**El atacante aislado.** Sin un segundo equipo, `scripts/attacker-ns.sh` crea un ***network namespace*** llamado `atk`: una pila de red aislada dentro del PC, con su propia dirección, unida al puente por un cable virtual (*veth*). Su tráfico entra por la LAN como si viniera de otro equipo.

**Ética.** Los ataques se lanzan solo desde `atk` y solo contra equipos propios (el PC y un móvil propio), nunca contra terceros ni contra Internet. Los servicios atacados (un servidor web y un SSH temporal) escuchan solo en la LAN del laboratorio, la fuerza bruta usa un usuario que no existe y la inundación SYN va a ritmo limitado. El registro DNS y el tráfico guardan la actividad de quien se conecte: se avisa a esas personas y esos datos nunca entran en el repositorio.

### 2.2 La agregación, contra la fatiga de alertas

La **fatiga de alertas** aparece cuando un sistema avisa tanto que quien lo vigila deja de hacerle caso. Con tráfico normal, el modelo marca algún flujo suelto: en una grabación de 23 minutos de un móvil, el modelo anterior (sin aumento) marcó 61 de 1.745 flujos. Un ataque produce cientos o miles de flujos parecidos en poco tiempo. El agregador cuenta flujos de la misma clase en una ventana:

| Clave | Regla | Rol en la alerta |
|---|---|---|
| Mismo origen | 20 flujos en 60 s | `origen`: la IP es el atacante |
| Mismo destino, al menos 3 orígenes | 20 flujos en 60 s | `destino`: la IP es la víctima (típico de un DDoS) |
| `FuerzaBruta`, misma pareja atacante-objetivo | 10 flujos en 120 s | `origen`, con el objetivo aparte |

La fuerza bruta tiene regla propia porque hydra hace unos 13 intentos por minuto. Tras una alerta hay un enfriamiento: el mismo atacante no genera otra de esa clase durante la ventana, para que un ataque largo no dé decenas de alertas repetidas. Cada alerta indica la clase, el atacante (el cliente, que usa un puerto efímero), los puertos tocados, cuántos flujos y equipos implica, la confianza media y los identificadores de sus flujos. Los 61 flujos sueltos de la grabación no dieron ninguna alerta. El precio: un ataque más lento que el umbral no genera alerta agregada.

### 2.3 Piezas de la Fase 2

El detector escribe sus ficheros con un formato fijo (el **contrato**), un **colector** añade el DNS y los equipos conectados, y un **backend** en Rust y un **frontend** en Angular los muestran (sección 10).

## 3. Datos

### 3.1 CIC-IDS2017 reprocesado con nfstream

CIC-IDS2017, del Canadian Institute for Cybersecurity, son cinco días de julio de 2017 de una red de oficina simulada, con ataques a horas conocidas. Usamos el lunes (solo tráfico normal), el martes, el miércoles y el viernes: unos 43 GB de PCAP. No usamos sus tablas CSV, calculadas con otra herramienta que no tendríamos en vivo: reprocesamos los PCAP con nfstream. Un flujo es de un ataque si su par de IPs atacante-víctima coincide y empieza dentro de la ventana del ataque, con las ventanas corregidas por Engelen y otros (2021).

| Día | Benigno | PortScan | DoS | DDoS | FuerzaBruta |
|---|---|---|---|---|---|
| Lunes | 410.942 | 0 | 0 | 0 | 0 |
| Martes | 341.166 | 0 | 0 | 0 | 6.993 |
| Miércoles | 346.071 | 0 | 197.205 | 0 | 0 |
| Viernes | 314.526 | 160.385 | 0 | 94.371 | 0 |
| **Total** | **1.412.705 (75 %)** | 160.385 (9 %) | 197.205 (11 %) | 94.371 (5 %) | 6.993 (0,4 %) |

![Barras horizontales por día con el número de flujos de cada clase](informe/figuras/flujos-por-clase-y-dia.png)

*Figura 1. Flujos por clase y día, en escala logarítmica. Cada ataque ocupa un solo día; hay 200 flujos benignos por cada uno de fuerza bruta.*

### 3.2 Las 59 *features*

Una ***feature*** es cada número de entrada del modelo. Casi todas vienen en tres direcciones: la conversación entera, la ida y la respuesta.

| Grupo | Contenido | Cuántas |
|---|---|---|
| Protocolo | Protocolo y versión de IP | 2 |
| Volumen | Duración, paquetes y bytes | 9 |
| Tamaño de paquete | Mínimo, medio, desviación y máximo | 12 |
| Tiempo entre paquetes | Mínimo, medio, desviación y máximo | 12 |
| Banderas TCP | SYN, CWR, ECE, URG, ACK, PSH, RST y FIN | 24 |

No hay IPs, MACs, puertos de origen ni horas, a propósito: dicen *quién* y *cuándo*, no *cómo se comporta* el flujo. Con ellas, el modelo aprendería qué equipos atacaban en el dataset, algo falso en cualquier otra red. El puerto de destino quedó como experimento aparte, porque puede ser un atajo ("puerto 22 = fuerza bruta").

### 3.3 Superpaquetes

La trama Ethernet más grande que se ve al capturar mide 1514 bytes. CIC-IDS2017 contiene "paquetes" de decenas de miles de bytes, porque la tarjeta de red juntó varios antes de entregarlos. Los llamamos **superpaquetes**. Son un artefacto de la grabación y en nuestra captura no aparecen.

![Dos paneles con el porcentaje de flujos con superpaquetes y con duración de 0 ms, por clase](informe/figuras/superpaquetes-y-duracion-0.png)

*Figura 2. Los dos rasgos del dataset que no existen en vivo: el 99 % del DDoS y el 85 % del DoS tienen superpaquetes, y el 95 % de los escaneos dura 0 ms, porque las víctimas respondían al instante por cable.*

Con dos reglas ("hay superpaquetes" y "dura 0 ms") se acierta casi todo el DDoS y el PortScan. Son **atajos**: funcionan en el dataset por cómo se grabó, no por cómo es el ataque.

### 3.4 Exploración

- **Copias exactas.** Los 160.385 flujos de PortScan son solo 212 vectores distintos, y el 99,2 % del PortScan del test tiene una copia exacta en el entrenamiento. En FuerzaBruta (0,2 %) y DDoS (1 %) casi no hay copias: ahí el test sí mide generalización.
- **Etiquetas en conflicto.** El 47 % de los flujos de PortScan es idéntico a flujos de otra clase (un intento de conexión rechazado es igual venga de donde venga). Ningún modelo puede acertar los dos: es **error irreducible**.
- **Redundancia.** Hay cuatro *features* constantes y 29 parejas con correlación de 0,95 o más.

![Cinco paneles de dispersión PCA, uno por clase, sobre el fondo gris de todas las clases](informe/figuras/pca-por-clase.png)

*Figura 3. Flujos proyectados con PCA (análisis de componentes principales) en sus dos ejes principales, que explican el 57 % y el 12 % de la variación. DoS y DDoS comparten franja, PortScan se reduce a unos pocos puntos y FuerzaBruta forma un grupo aparte.*

### 3.5 Separación temporal, con hueco

Flujos seguidos de un ataque son casi copias; barajados al azar, el test tendría gemelos del entrenamiento. Por eso, dentro de cada día y de cada herramienta de ataque, los flujos se ordenan por hora y se corta en el 70 %: antes, entrenamiento y validación (85/15, cortados igual); después, test. Los flujos de los 120 s previos a cada corte (el **hueco**) se descartan, para que una sesión partida no quede a los dos lados.

| Clase | Entrenamiento | Validación | Test | Hueco |
|---|---|---|---|---|
| Benigno | 830.852 (→ 300.000) | 147.273 | 423.815 | 10.765 |
| PortScan | 390 | 8.904 | 48.126 | 102.965 |
| DoS | 71.971 | 17.209 | 59.188 | 48.837 |
| DDoS | 38.652 | 8.423 | 28.315 | 18.981 |
| FuerzaBruta | 3.730 | 701 | 2.098 | 464 |

nmap genera miles de flujos por segundo, así que el hueco se come casi todo el escaneo de entrenamiento: quedan 390 flujos.

### 3.6 Preprocesado, submuestreo y pesos de clase

- **Preprocesado de las redes:** logaritmo con signo y **z-score** (restar la media y dividir por la desviación), con media y desviación calculadas solo con el entrenamiento, un suelo de 0,01 en la desviación y recorte a ±10. El Random Forest no lo necesita.
- **Submuestreo:** cada clase se limita a 300.000 flujos de entrenamiento; solo afecta a `Benigno`.
- **Pesos de clase:** en la pérdida, cada clase pesa `N / (K · n_c)` (total de flujos entre número de clases por flujos de la clase), con tope 50. Quedan Benigno 0,28, DoS 1,15, DDoS 2,15, FuerzaBruta 22,2 y PortScan 50 (212 sin tope). Sin pesos, el modelo ignoraría las clases raras.

## 4. Modelos

| Modelo | Parámetros | Papel |
|---|---|---|
| Random Forest | 200 árboles | Línea base clásica |
| ResidualMLP | 58.629 | Red principal, la desplegada |
| CNN1D | 6.853 | Contraste |
| FT-Transformer | 62.933 | Comparación de arquitectura |

**Random Forest.** 200 árboles de decisión que votan, con pesos de clase. En datos tabulares los árboles suelen igualar a las redes (Grinsztajn y otros, 2022): sin esta comparación, la red no demuestra nada.

**ResidualMLP.** Un perceptrón multicapa: capas lineales con una no linealidad (ReLU) entre ellas.

```
entrada (59) → Linear 59→128 → 3 bloques → Linear 128→5 → logits
bloque: x → Linear 128→128 → BatchNorm → ReLU → Dropout(0,2) → + x
```

La **conexión residual** suma la entrada del bloque a su salida: el bloque solo aprende una corrección y el gradiente fluye mejor (He y otros, 2015). **BatchNorm** normaliza las activaciones de cada lote. **Dropout** apaga al azar el 20 % de las neuronas al entrenar, para que no memorice. El **softmax** convierte los cinco **logits** (puntuaciones) en probabilidades.

**CNN1D.** Dos convoluciones 1D con ventana de 3 (32 y 64 filtros), un promedio global y una capa lineal. Una convolución supone que lo cercano está relacionado, como los píxeles vecinos; el orden de nuestras *features* es arbitrario, así que está para comprobar con datos que esa suposición falla.

**FT-Transformer** (Gorishniy y otros, NeurIPS 2021). Convierte cada *feature* en un **token** (un vector de 48 números) y añade un token **CLS**, aprendido, que resume el flujo. Tres bloques de **atención** con 4 cabezas reescriben cada token como mezcla ponderada de todos, con pesos que salen de compararlos entre sí; la clase se predice desde el CLS. Tiene casi los mismos parámetros que la ResidualMLP, a propósito: se comparan arquitecturas, no tamaños.

### 4.1 Por qué estos tres modelos

No son modelos al azar: repiten el diseño de Gorishniy y otros (NeurIPS 2021), el artículo que propuso el FT-Transformer. Allí se comparan, en muchas tablas de datos, árboles de decisión, una red densa con conexiones residuales (casi igual a nuestra ResidualMLP) y el FT-Transformer. Sus conclusiones: la red residual es una base sorprendentemente fuerte, el FT-Transformer suele ganar por poco pero cuesta más, y ningún modelo supera siempre a los árboles. Cada modelo responde una pregunta:

| Modelo | Pregunta que responde |
|---|---|
| Random Forest | ¿Basta un modelo clásico? |
| ResidualMLP | ¿Basta una red densa sencilla? |
| FT-Transformer | ¿Aporta la atención? |
| CNN1D | ¿Sirve suponer que las medidas vecinas están relacionadas? (contraste) |

**Qué aporta la atención, en teoría.** Para entender «banco» en «me senté en el banco del parque», un modelo de texto mira «parque». La atención reescribe cada palabra como mezcla de las demás, con pesos que dependen de la frase concreta. En el FT-Transformer cada medida del flujo es una palabra, y para cada flujo decide qué medidas combinar: con dos paquetes, los SYN y los RST; con un flujo largo, los tiempos. Una red densa también mezcla todas las medidas, pero con los mismos pesos para todos los flujos; la atención, con pesos que cambian de un flujo a otro.

**Por qué no seguimos con él.** Empató con la red residual (7.4) y es 93 veces más lento, porque la atención compara cada token con todos los demás (60 × 60 pares por cabeza y bloque). Lo que movió el resultado fue arreglar los datos (5.2), no cambiar de arquitectura; hacerlo más grande lo haría más lento y, con 390 flujos de PortScan para entrenar, más propenso a memorizar. Además, nuestra entrada no aprovecha lo que la atención hace mejor: cada flujo es una fila fija de 59 números sin orden, no una secuencia. Encajaría en la secuencia de paquetes de una conexión o en la de flujos de un equipo a lo largo del tiempo (sección 12).

### 4.2 Las familias del curso

| Familia (sesión) | ¿Probada? | Motivo |
|---|---|---|
| Redes densas (S1) | Sí | Encajan con 59 números por flujo. Es la desplegada. |
| CNN (S2) | Sí | Como contraste: supone vecindad entre entradas. |
| YOLO y segmentación (S3) | No | Trabajan sobre imágenes, y nuestra entrada no lo es. |
| GAN (S4) | No | Generan datos; aquí hay que clasificar, y para variar los datos bastó un aumento simple (5.2). |
| GNN (S4) | No | El grafo de quién habla con quién usa las IPs que el modelo excluye. Trabajo futuro. |
| RNN y LSTM (S5) | No | El diseño dejó los modelos secuenciales como extensión; la secuencia la resume la agregación. Trabajo futuro. |
| Transformer (S5) | Sí | Para medir si la atención aporta. |
| LLM (S6) | No | Trabajan con texto y no clasificarían en CPU los miles de flujos por segundo de un escaneo. |

## 5. Entrenamiento

- **Pérdida:** **entropía cruzada** (castiga dar poca probabilidad a la clase correcta) con los pesos de clase.
- **Optimizador:** **AdamW**, que adapta el paso de cada peso y aplica *weight decay* (encoger un poco los pesos en cada paso, una regularización). Tasa de aprendizaje 1e-3 y *weight decay* 1e-4; el FT-Transformer usa 1e-4 y 1e-5, como su artículo.
- **Lotes y épocas:** lotes de 1.024 flujos y como máximo 30 épocas (pasadas completas por los datos).
- **Parada temprana:** si la macro-F1 de validación no mejora en 5 épocas, se para y se restauran los pesos de la mejor época, para evitar el **sobreajuste** (memorizar en vez de generalizar).
- **Hardware:** los experimentos de la fase de rigor se entrenaron en una GPU (RTX 3060); el modelo vuelve a CPU, donde corre el detector.

### 5.1 Variantes

| Variante | Qué cambia |
|---|---|
| `base` | Datos tal cual |
| `cap` | Tope de 1514 B en los tamaños de paquete (757 B en su desviación), también en vivo |
| `cap_lat` | El tope más el retraso simulado. Es la desplegada |

### 5.2 El aumento de latencia como aleatorización de dominio

Un escaneo nmap contra un móvil del laboratorio no daba alerta. El móvil, por Wi-Fi, responde con 100 a 240 ms de retraso, y el modelo había aprendido "escaneo = 0 ms". El arreglo es un **aumento de datos** (modificar los ejemplos de entrenamiento para que el modelo vea variantes que el dataset no tiene) usado como **aleatorización de dominio**: variar al azar lo que cambia entre el dataset y la red real, para que el modelo no dependa de ello. En cada época, a la mitad de los flujos con respuesta se les suma un retraso al azar de 0,1 a 300 ms (en escala logarítmica). Solo cambian la duración y los tiempos entre paquetes. La validación y el test no se aumentan.

## 6. Metodología de evaluación

**Métricas.** La **precisión** de una clase es la fracción de lo marcado como esa clase que lo era (baja = falsas alarmas). El **recall** es la fracción de los casos reales encontrados (bajo = ataques que se escapan). El **F1** es su media armónica, y la **macro-F1**, la métrica principal, promedia las cinco clases con el mismo peso. La **accuracy** no sirve sola: decir siempre `Benigno` acertaría el 75 % sin detectar nada.

**Test sin superpaquetes.** Es la parte del test sin paquetes de más de 1514 B: 432.386 de 561.542 flujos. Es lo más parecido al vivo; su equivalente en validación ("ssp" en las tablas) es el que se usa para elegir.

**Tres semillas.** Cada modelo y variante se entrena con las semillas 0, 1 y 2, y se da la media ± desviación. Si dos modelos difieren menos que la desviación, es un **empate dentro del ruido**.

**Regla de elección.** Antes se eligió la variante mirando el test, lo que lo convierte en parte del ajuste. Se corrigió así:

1. Se fijan los requisitos de despliegue sin mirar el test, a partir de lo aprendido en vivo: tope de paquete (en vivo no hay superpaquetes), robustez al retraso (la víctima puede tardar de 100 a 240 ms) y coste compatible con tiempo real en CPU.
2. Entre los modelos que los cumplen, gana la mejor validación sin superpaquetes.
3. El test se mira una sola vez, al final.

Así se separan dos preguntas: qué arquitectura aprende mejor (se comparan todas por validación) y cuál se despliega (requisitos primero, validación después).

**Fuga de datos.** Es que información de validación o test influya en el entrenamiento. Se evita con la separación temporal con hueco, la normalización ajustada solo con el entrenamiento, el aumento solo en el entrenamiento, la ausencia de IPs y horas entre las *features* y la elección sin test. La fuga inevitable se mide: las copias de PortScan (3.4).

## 7. Resultados

### 7.1 Comparación de modelos

Macro-F1, media ± desviación de 3 semillas:

| Variante | Modelo | Validación ssp | Test ssp | Test completo |
|---|---|---|---|---|
| base | Random Forest | 0,872 ± 0,000 | 0,866 ± 0,000 | 0,990 ± 0,000 |
| base | ResidualMLP | 0,862 ± 0,003 | 0,860 ± 0,001 | 0,987 ± 0,001 |
| base | CNN1D | 0,765 ± 0,042 | 0,764 ± 0,054 | 0,963 ± 0,007 |
| cap | Random Forest | 0,872 ± 0,000 | 0,866 ± 0,000 | 0,990 ± 0,000 |
| cap | ResidualMLP | 0,820 ± 0,047 | 0,826 ± 0,046 | 0,988 ± 0,001 |
| cap | CNN1D | 0,750 ± 0,031 | 0,745 ± 0,035 | 0,971 ± 0,006 |
| cap_lat | Random Forest | 0,871 ± 0,000 | 0,865 ± 0,001 | 0,990 ± 0,000 |
| **cap_lat** | **ResidualMLP** | **0,861 ± 0,004** | **0,862 ± 0,004** | **0,988 ± 0,002** |
| cap_lat | CNN1D | 0,789 ± 0,014 | 0,795 ± 0,018 | 0,970 ± 0,009 |
| cap_lat | FT-Transformer | 0,870 ± 0,012 | 0,860 ± 0,004 | 0,986 ± 0,001 |

![Dos paneles de puntos con barras de error: macro-F1 sin superpaquetes por modelo y variante, en validación y test](informe/figuras/comparacion-modelos.png)

*Figura 4. Macro-F1 sin superpaquetes; cada punto es la media de 3 semillas y la barra, su desviación. El Random Forest apenas varía; la barra larga de la ResidualMLP en `cap` es la semilla que perdió todo el DDoS.*

- **El Random Forest gana por unas 0,01** en las tres variantes, como es habitual en datos tabulares.
- **La red detecta más DoS:** recall de 0,897 frente a 0,866, y 0,96 frente a 0,88-0,89 en DoS lento (Slowhttptest y slowloris).
- **La CNN es la peor y la más inestable.**
- **El aumento estabiliza la red:** la desviación baja de 0,046 (`cap`) a 0,004 (`cap_lat`). Actúa también como regularización.
- **Una sola semilla engaña:** la semilla 0 de `cap` daba recall 0 en DDoS sin superpaquetes; otro entrenamiento igual, 0,945.

Recall por clase de la red desplegada (test sin superpaquetes): Benigno 0,995, PortScan 0,998, DoS 0,897, DDoS 0,937 y FuerzaBruta 0,983.

**Por qué 0,86 y no 0,99.** Sin superpaquetes quedan solo 310 flujos de DDoS. La red (semilla 0) marca como DDoS 740 benignos, solo el 0,2 % de 372.095, pero bastan para bajar el F1 de DDoS a 0,44. Las otras cuatro clases tienen F1 entre 0,89 y 0,996. En vivo, la agregación descarta esos flujos sueltos.

![Seis paneles: pérdida y macro-F1 de validación por época de ResidualMLP, CNN1D y FT-Transformer, una línea fina por semilla](informe/figuras/curvas-aprendizaje.png)

*Figura 5. Curvas de aprendizaje (`cap_lat`); los puntos marcan la época elegida. La ResidualMLP llega arriba en 2 épocas y luego oscila; la CNN es la más ruidosa; el FT-Transformer sube despacio y suave. La pérdida de validación queda bajo la de entrenamiento porque al entrenar hay* dropout *y retraso simulado.*

### 7.2 Robustez con víctima lenta

Se sumó un retraso fijo a la respuesta de todos los flujos del test y se midió qué fracción del PortScan se detecta con confianza de 0,8 o más. Media de 3 semillas:

| Retraso | RF `cap_lat` | Red `cap_lat` | Red `cap` | RF `cap` |
|---|---|---|---|---|
| 0 ms | 0,993 | 0,997 | 0,998 | 0,993 |
| 5 ms | 0,993 | 0,995 | 0,994 | 0,011 |
| 20 ms | 0,80 ± 0,33 | 0,993 | 0,29 ± 0,24 | 0,006 |
| 100 ms | 0,43 | 0,993 | 0,012 | 0,006 |
| 240 ms | 0,42 | 0,993 | 0,011 | 0,006 |

La red con aumento detecta el 99 % con cualquier retraso; el Random Forest, entrenado con los mismos datos aumentados, cae al 42 %. Sin aumento fallan los dos. Darle al Random Forest 5 o 10 copias aumentadas no cambia nada (0,421 de 20 a 240 ms, semilla 0): el problema es el tipo de modelo. Nuestra hipótesis, sin comprobar, es que los árboles cortan por umbrales fijos de duración y la red aprende una función más suave.

**Matiz de optimismo.** La prueba aplica el mismo tipo de cambio que el aumento, así que favorece a los modelos entrenados con él. Las comprobaciones independientes son el escaneo sintético y el vivo (sección 9).

### 7.3 Ablaciones

Una **ablación** quita una pieza y mide cuánto empeora. Referencia: ResidualMLP `cap_lat`, 0,861 ± 0,004.

| Se quita | Validación ssp | Diferencia | Recall DDoS ssp | Conclusión |
|---|---|---|---|---|
| Pesos de clase | 0,778 ± 0,001 | −0,083 | 0 en las 3 semillas | Imprescindibles |
| Conexiones residuales | 0,829 ± 0,026 | −0,032 | 0,942 | Ayudan y estabilizan |
| *Dropout* | 0,848 ± 0,030 | −0,012 | 0,938 | Sin diferencia clara |
| BatchNorm | 0,859 ± 0,006 | −0,001 | 0,955 | Sin diferencia |

![Dos paneles de puntos con barras de error: macro-F1 sin superpaquetes de cada ablación, en validación y test](informe/figuras/ablacion.png)

*Figura 6. Macro-F1 sin superpaquetes al quitar cada componente. Quitar los pesos de clase es lo que más daña; quitar BatchNorm no cambia nada.*

Sin pesos de clase, la macro-F1 global de validación **sube** (0,995 frente a 0,988), pero se pierde todo el DDoS sin superpaquetes, el único que existe en vivo. Una métrica global puede mejorar mientras desaparece el caso que importa. El BatchNorm, con entradas ya estandarizadas, no aporta aquí.

### 7.4 El Transformer y su coste

Con la semilla 0 sola, el FT-Transformer parecía mejor (0,871 en validación). Con tres semillas empata con la ResidualMLP: 0,870 ± 0,012 frente a 0,861 ± 0,004 en validación y 0,860 frente a 0,862 en test. Es más inestable y **93 veces más lento** en CPU (0,34 frente a 0,0037 ms por flujo), porque la atención compara 60 × 60 pares de tokens por cabeza y bloque. Eso limita el detector a unos 3.000 flujos por segundo, en el límite de un escaneo, así que no se despliega. En estos datos, la atención no mejora claramente a una red densa del mismo tamaño, algo coherente con la literatura sobre datos tabulares.

### 7.5 Falsas alarmas por flujo

En la prueba de víctima lenta, los modelos marcan como ataque entre el 0,2 % y el 0,4 % de los flujos normales, con cualquier retraso. En otra muestra del test (semilla 0), que también incluye el modelo sin aumento y el FT-Transformer, la red sin aumento marca el 0,14 %; con aumento, el 0,35 %; el FT-Transformer, el 0,50 %. Son flujos sueltos que la agregación absorbe.

## 8. Interpretabilidad

Los **gradientes integrados** (Sundararajan, Taly y Yan, ICML 2017) reparten la puntuación de una clase entre las *features*. Se camina en 128 pasos desde un flujo de referencia (la media del entrenamiento) hasta el flujo real, calculando en cada paso el **gradiente**: cuánto subiría la puntuación si cada *feature* subiera un poco. La atribución es el gradiente medio por lo que se movió la *feature*; las atribuciones suman la diferencia de puntuaciones (error medio del 0,06-0,23 %). Se usaron 1.000 flujos de validación por clase. Dicen en qué se apoya **el modelo**, no qué causa el ataque: por eso destapan atajos.

**¿Quitó el aumento el atajo de 0 ms?** Atribución media absoluta en PortScan, modelos de la Fase 1:

| *Feature* | Sin aumento | Con aumento |
|---|---|---|
| Paquetes SYN de ida | 1,40 | 1,26 |
| Tamaño máximo de paquete de ida | 1,27 | 1,11 |
| **Tiempo medio entre paquetes** | **1,24** | **0,39** |
| Duración | 0,86 | 0,69 |

![Barras horizontales: las 12 features con más atribución para PortScan, sin aumento (liso) y con aumento (rayado)](informe/figuras/gradientes-integrados-portscan.png)

*Figura 7. Gradientes integrados para PortScan: modelo sin aumento (barras lisas) y con aumento (rayadas). El peso del tiempo entre paquetes cae a un tercio, y el modelo con aumento se apoya en lo que define un escaneo: un SYN y paquetes pequeños.*

Cada clase se apoya en algo con sentido: FuerzaBruta en los paquetes PSH de ida (uno por intento de contraseña), DoS en el tamaño medio de paquete. Pero aparecen dos atajos probables:

- **"UDP = normal".** `Benigno` se apoya sobre todo en el protocolo: el 60 % del tráfico normal es UDP y los ataques son TCP en el 99,8 % o más. Un ataque por UDP pasaría por normal.
- **"60 B = DDoS".** En el 100 % del DDoS, el paquete más pequeño del atacante mide 60 B (un ACK sin opciones), frente al 25 % del tráfico normal. Parece una huella de los equipos atacantes del dataset, no del ataque.

Las atribuciones cambian entre reentrenamientos, porque hay *features* muy correlacionadas: solo interpretamos tendencias claras.

## 9. Validación en vivo

### 9.1 Fase 1

Los ataques se lanzaron desde el *namespace* `atk` (2.1). Primero, un escaneo sintético de 1.000 puertos, con la víctima respondiendo con retrasos de 0,03 a 240 ms. El modelo sin aumento lo detectó hasta 1 ms; a 5 ms acertó la clase con confianza menor que 0,8, y desde 20 ms lo dio todo por `Benigno`. El modelo con aumento lo detectó 1.000/1.000 con todos los retrasos.

| Prueba en vivo | Resultado |
|---|---|
| nmap contra el PC y contra el móvil | `PortScan` (contra el móvil, solo tras el aumento) |
| hydra contra SSH | `FuerzaBruta` |
| slowhttptest (DoS lento) | Detectado unos 10 s después de empezar, con atacante y objetivo correctos, pero con clase `FuerzaBruta` |
| hping3 (inundación SYN, contraste) | Sale como `PortScan` |
| Móvil navegando 15 min y grabación de 23 min | 0 alertas agregadas |

### 9.2 Cambio de modelo del 11 de diciembre

Desde el 11 de diciembre se despliega la ResidualMLP `cap_lat` de la semilla 1, la mejor en validación sin superpaquetes (0,8635, en empate con la semilla 2). Frente al modelo de la Fase 1 (misma receta, otro entrenamiento) mejora el test sin superpaquetes (0,863 frente a 0,856) y la precisión de fuerza bruta (0,987 frente a 0,949). Pasa el escaneo sintético por el detector completo con 1.000/1.000 y una alerta en todos los retrasos. **Falta repetir la validación en vivo** con él. El modelo de la Fase 1 queda como respaldo (`best_cap_lat_fase1.pt`).

## 10. Panel de la Fase 2: el puesto de operación de seguridad

La Fase 2 convierte las alertas en una herramienta de trabajo para el responsable de seguridad de la red, sin tocar el modelo. El panel solo muestra: no controla el detector.

**Para operar:**
- **Alertas en tiempo real:** un contador siempre visible y una lista en directo, con filtros por estado, clase, IP y fechas.
- **Triaje:** cada alerta muestra sus flujos y los datos del modelo, y se marca como "revisada" o "falsa alarma", con nota e historial. Se puede exportar.
- **Contexto para investigar:** gráfico de tráfico con los picos y las alertas encima, equipos que más consumen, conversaciones, destinos externos (países, ASN y dominios, sacados del DNS) e inventario de dispositivos (IP, MAC, fabricante, nombre y última vez visto). Responde a qué equipo es el atacante, con quién más habló y si es un dispositivo desconocido.

**Cómo está construido:**
- **Contrato:** seis ficheros JSONL con JSON Schema en `contract/v1/`: las tres salidas de alertas, todo el tráfico, las consultas DNS y los equipos conectados. Se eligieron ficheros para que el detector, que corre como root, no dependa del backend.
- **Colector** (`nids.collect`): DNS y concesiones DHCP de dnsmasq.
- **Backend** (Rust y PostgreSQL) y **frontend** (Angular), en construcción.
- **Seguridad del propio panel:** el backend y la base de datos escuchan solo en la máquina local, hay una única cuenta con contraseña protegida con argon2, no hay secretos en el repositorio y el backend solo lee los ficheros. Las alertas se guardan siempre; el tráfico detallado y el DNS, 7 días.
- **Datos inventados** (`nids.fakedata`) para desarrollar sin el laboratorio.

## 11. Limitaciones

1. **Conjunto cerrado:** un ataque nuevo cae en la clase más parecida (una inundación SYN sale como `PortScan`) o en `Benigno`.
2. **DoS lento y fuerza bruta se confunden en vivo:** flujo a flujo, ambos son muchas conexiones cortas contra un servicio.
3. **Solo 390 PortScan de entrenamiento**, y su recall de 0,998 mide sobre todo copias.
4. **Error irreducible** en el 47 % del PortScan.
5. **Confianza no calibrada:** 0,9 no significa un 90 % de acierto.
6. **Dataset de 2017 y de otra red**, y validación en vivo pequeña, pendiente con el modelo nuevo.
7. **Atajos sin corregir:** "UDP = normal" y "60 B = DDoS".
8. **Ataques lentos:** menos de 20 flujos por minuto no generan alerta agregada.
9. **Visibilidad:** el tráfico entre dos clientes Wi-Fi puede no pasar por el PC, el DNS cifrado no aparece en el registro y el multicast y el broadcast no se clasifican.

## 12. Trabajo futuro

- ***Fine-tuning* con datos propios:** seguir entrenando el modelo con sesiones etiquetadas del laboratorio, para separar DoS lento y fuerza bruta.
- **Autoencoder para ataques desconocidos:** aprende a reconstruir el tráfico normal y marca lo que no sabe reconstruir.
- **Modelos de secuencias o GNN** en lugar de las reglas de agregación, que un escaneo lento puede esquivar.
- **Medir falsas alarmas por día** de uso real, no solo por flujo.
- **Otro dataset**, para comprobar que lo aprendido no depende de CIC-IDS2017.
- **Pasar de detectar a bloquear (IPS):** la topología ya lo permite, pero exige muy pocas falsas alarmas.

## 13. Cómo reproducirlo

Los datos y modelos no están en el repositorio; el dataset se prepara con `docs/dataset-howto.md`.

```bash
uv sync && uv run pytest
uv run python -m nids.dataset build --day tuesday        # repetir con monday, wednesday y friday
uv run python -m nids.train --cap-packet-size --augment-latency         # -> artifacts/best_cap_lat.pt
uv run python -m nids.train --cap-packet-size --augment-latency --models ft_transformer --seed 0 --out artifacts/runs/cap_lat_ft/s0
uv run python -m nids.train --cap-packet-size --augment-latency --models residual_mlp --ablation sin_residual --seed 0 --out artifacts/runs/cap_lat_abl/s0
uv run python -m nids.results --runs artifacts/runs --out resultados     # tablas, elección y figuras
uv run python -m nids.explain --model artifacts/best_cap.pt --compare artifacts/best_cap_lat.pt --steps 128 --out explicacion
uv run python -m nids.live --source grabacion.pcap --model artifacts/best_cap_lat.pt --alerts /tmp/alerts.jsonl
sudo .venv/bin/python -m nids.live --source br-nids --model artifacts/best_cap_lat.pt --alerts alerts.jsonl   # en vivo
```

La prueba en vivo completa está en `docs/runbook-live-validation.md`.

## 14. Glosario

| Término | Qué es |
|---|---|
| Ablación | Quitar una pieza del modelo y medir cuánto empeora |
| Aleatorización de dominio | Variar al azar al entrenar lo que cambia entre el dataset y el mundo real |
| Atajo | Regla que funciona en el dataset por cómo se grabó y falla en el uso real |
| Atención | Mezclar los tokens con pesos que salen de compararlos entre sí |
| Cortafuegos | Filtro que deja pasar o bloquea tráfico según reglas; no juzga lo que deja pasar |
| Fatiga de alertas | Ignorar los avisos porque llegan demasiados |
| Firma | Patrón escrito a mano que identifica un ataque conocido |
| *Feature* | Cada número de entrada del modelo |
| Flujo | Los paquetes de una conversación, en los dos sentidos |
| Fuga de datos | Que validación o test influyan en el entrenamiento |
| Macro-F1 | Media del F1 de las clases, todas con el mismo peso |
| *Network namespace* | Pila de red aislada dentro de un mismo equipo |
| Recall | Fracción de los casos reales que el modelo encuentra |
| Superpaquete | "Paquete" de más de 1514 B que solo existe en el dataset |
