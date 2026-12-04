# Contrato de datos entre la detección y el backend (v1)

Este documento es para quien va a leer los datos del detector sin conocer el proyecto. El detector (`nids.live`) vigila la red de laboratorio del PC del usuario y avisa de ataques. Un segundo proceso (`nids.collect`) apunta las consultas DNS y los dispositivos que se conectan. Los dos escriben ficheros de texto en un **directorio de datos**. El backend del panel lee esos ficheros y los guarda en PostgreSQL. Ese directorio es la única frontera entre la detección y el backend: aquí se fija qué ficheros hay, qué significa cada campo y cómo hay que leerlos.

El diseño completo está en [docs/superpowers/specs/2026-12-03-nids-phase2-design.md](../superpowers/specs/2026-12-03-nids-phase2-design.md). Si este documento y el diseño chocan, gana el diseño.

## Términos

- **JSONL** (*JSON Lines*): un fichero de texto con un objeto JSON por línea. Cada línea es un registro completo.
- **Flujo**: una conversación entre dos equipos, tal como la agrupa [nfstream](https://www.nfstream.org/): mismas IPs, mismos puertos y mismo protocolo. Tiene una hora de inicio y de fin, y cuenta los bytes y paquetes en cada sentido.
- **Cliente y servidor**: el cliente es quien inicia la conexión, normalmente con un puerto alto temporal (*puerto efímero*, 32768 o más). El servidor es el otro extremo, con un puerto de servicio (80, 443, 22...). En las alertas, el cliente es el **atacante** y el servidor el **objetivo**.
- **Alerta por flujo**: el modelo marca un flujo concreto como ataque.
- **Alerta agregada**: un ataque. Se emite cuando se juntan bastantes alertas por flujo de la misma clase en una ventana de tiempo: 20 flujos en 60 s desde el mismo origen (o desde 3 o más orígenes contra el mismo destino), y para `FuerzaBruta` 10 flujos en 120 s por pareja de atacante y objetivo.
- **Enfriamiento** (*cooldown*): después de una alerta agregada, su clave (atacante y clase, u objetivo y clase) no genera otra alerta durante una ventana (60 s, o 120 s en `FuerzaBruta`). Así un ataque largo no produce decenas de alertas repetidas.
- **UUID**: un identificador aleatorio de 128 bits escrito como texto, por ejemplo `3f2b8c1e-5d4a-4c6b-9e7f-1a2b3c4d5e6f`. Sirve para enlazar líneas de ficheros distintos.
- **JSON Schema**: un formato estándar para describir qué campos lleva un JSON y de qué tipo. Hay librerías para comprobarlo en Python, Rust y casi cualquier lenguaje.

## Dónde están los ficheros

- En el PC del usuario, con el laboratorio en marcha: `data/live/`.
- Datos de prueba inventados, en cualquier PC: `data/sample/` (los genera `nids.fakedata`, ver [guia-backend.md](guia-backend.md)).
- Los dos directorios están en `.gitignore`: nunca se suben a git.
- El backend recibe la ruta en la variable de entorno `NIDS_DATA_DIR`. Solo lee ese directorio: nunca escribe en él ni ejecuta nada del detector.

Los esquemas están en [contract/v1/](../../contract/v1/), uno por tipo de línea, y hay un ejemplo pequeño de cada fichero en [contract/v1/examples/](../../contract/v1/examples/).

## Los seis ficheros

Los nombres son fijos.

| Fichero | Lo escribe | Una línea es | Esquema | Para qué lo usa el panel |
|---|---|---|---|---|
| `alerts.jsonl` | `nids.live` | Una alerta agregada, es decir, un ataque. | [alert.schema.json](../../contract/v1/alert.schema.json) | Página de alertas, contador de nuevas, tiempo real. |
| `alerts.flows.jsonl` | `nids.live` | Un flujo marcado como ataque con confianza igual o mayor que el umbral (0,8 por defecto). | [flow_alert.schema.json](../../contract/v1/flow_alert.schema.json) | Detalle de los flujos de una alerta. |
| `alerts.lowconf.jsonl` | `nids.live` | Un flujo sospechoso por debajo del umbral. | [flow_alert.schema.json](../../contract/v1/flow_alert.schema.json) | No se usa en esta fase. El backend lo ignora. |
| `traffic.flows.jsonl` | `nids.live` | Cada flujo que ve nfstream, normales incluidos, sin *features* (las medidas que usa el modelo). | [traffic_flow.schema.json](../../contract/v1/traffic_flow.schema.json) | Gráfico de tráfico y picos, top de hosts, conversaciones, destinos externos y volumen por dispositivo. |
| `dns.jsonl` | `nids.collect` | Una consulta DNS de un dispositivo, con su respuesta. | [dns.schema.json](../../contract/v1/dns.schema.json) | Top de dominios y relación dominio ↔ IP externa. |
| `leases.jsonl` | `nids.collect` | Un cambio en las concesiones DHCP (alta, renovación o baja). | [lease.schema.json](../../contract/v1/lease.schema.json) | Inventario de dispositivos: IP ↔ MAC ↔ hostname. |

`nids.live` y `nids.collect` son independientes: uno puede funcionar sin el otro. Si solo está uno en marcha, faltan los ficheros del otro, y el backend no debe fallar por eso.

### Horas

Todas las horas van en ISO 8601, en UTC, con milisegundos y sufijo `Z`: `2026-12-03T18:20:05.123Z`. El panel las pasa a la hora local al mostrarlas.

### `alerts.jsonl`: alertas agregadas

| Campo | Significado |
|---|---|
| `alert_id` | UUID de la alerta. |
| `ts` | Hora de emisión: la del flujo más reciente de su clave. |
| `type` | Siempre `"agregada"` en v1. |
| `label` | Clase de ataque: `PortScan`, `DoS`, `DDoS` o `FuerzaBruta`. |
| `role` | `"origen"` si `ip` es el atacante; `"destino"` si `ip` es la víctima de varios atacantes (típico de un DDoS). |
| `ip` | IP del atacante (`role` = `origen`) o de la víctima (`role` = `destino`). |
| `target` | Opcional. El objetivo concreto, cuando la clave lo incluye (por defecto en `FuerzaBruta`). |
| `flows` | Número de flujos de la ventana que disparó la alerta. |
| `confidence` | Confianza media del modelo en esos flujos, de 0 a 1. |
| `first_ts`, `last_ts` | Primer y último flujo de la ventana. |
| `dst_ports` | Puertos de destino distintos, de menor a mayor; como mucho los 10 primeros. |
| `peers` | Número de IPs distintas al otro lado: destinos si `role` es `origen`, orígenes si es `destino`. |
| `flow_ids` | `flow_id` de los flujos de la ventana. |

### `alerts.flows.jsonl` y `alerts.lowconf.jsonl`: flujos marcados

| Campo | Significado |
|---|---|
| `flow_id` | UUID del flujo. Es el mismo que el de su línea en `traffic.flows.jsonl`. |
| `ts` | Hora del último paquete del flujo. |
| `src_ip`, `src_port` | Cliente (atacante). |
| `dst_ip`, `dst_port` | Servidor (objetivo). |
| `protocol` | Número de protocolo IP: 6 TCP, 17 UDP, 1 ICMP. |
| `label` | Clase que predice el modelo. |
| `confidence` | Probabilidad que el modelo da a esa clase, de 0 a 1. |
| `alert_id` | Opcional. La alerta agregada a la que pertenece el flujo (ver "Cómo se enlazan alertas y flujos"). Solo aparece en `alerts.flows.jsonl`. |

### `traffic.flows.jsonl`: todo el tráfico

| Campo | Significado |
|---|---|
| `flow_id` | UUID del flujo. |
| `first_ts`, `last_ts` | Primer y último paquete. |
| `src_ip`, `src_port`, `src_mac` | Cliente. |
| `dst_ip`, `dst_port`, `dst_mac` | Servidor. |
| `protocol` | Número de protocolo IP. |
| `ip_version` | 4 o 6. |
| `src2dst_bytes`, `src2dst_packets` | Bytes y paquetes del cliente al servidor (subida, si el cliente es de la LAN). |
| `dst2src_bytes`, `dst2src_packets` | Bytes y paquetes del servidor al cliente (bajada). |
| `in_scope` | `false` para multicast y broadcast, que el detector no clasifica. El backend los excluye del tráfico total y del gráfico. |
| `expiration` | Por qué terminó el flujo: `"inactividad"` (15 s sin paquetes), `"corte"` (flujo largo cortado a los 120 s) o `"fin"` (fin de la captura). |

### `dns.jsonl`: consultas DNS

| Campo | Significado |
|---|---|
| `ts` | Hora de la consulta. |
| `client_ip` | Dispositivo que pregunta. |
| `qname` | Nombre consultado, por ejemplo `www.example.com`. |
| `qtype` | Tipo de registro: `A` (IPv4), `AAAA` (IPv6), `HTTPS`... |
| `answers` | Lista de **IPs** de la respuesta. Los nombres intermedios (registros CNAME, un nombre que apunta a otro nombre) se ignoran. Vacía si no hubo respuesta o no traía IPs. |
| `cached` | `true` si `dnsmasq` respondió desde su caché. |
| `result` | `"respuesta"` (con IPs), `"nxdomain"` (el nombre no existe), `"nodata"` (existe pero sin registros de ese tipo) o `"sin_respuesta"`. |

El colector da por cerrada una consulta cuando lleva 2 s sin líneas nuevas suyas en el registro de `dnsmasq`. Una respuesta que tarde más de 2 s puede quedar como `"sin_respuesta"`.

### `leases.jsonl`: dispositivos (DHCP)

DHCP es el servicio que da una IP a cada dispositivo al conectarse a la red. Una **concesión** (*lease*) es esa asignación: tal MAC tiene tal IP hasta tal hora.

| Campo | Significado |
|---|---|
| `ts` | Hora en que el colector vio el cambio. |
| `event` | `"alta"` (concesión nueva), `"renovacion"` (cambia la expiración o el hostname) o `"baja"` (desaparece). |
| `mac` | MAC del dispositivo, en minúsculas con dos puntos. |
| `ip` | IP concedida. |
| `hostname` | Nombre que anuncia el dispositivo, o `null`. |
| `expires` | Hora de expiración, o `null` si no expira o no se conoce. |

Al arrancar, el colector emite un `alta` por cada concesión vigente. Leyendo solo este fichero, desde el principio, se reconstruye el inventario.

## Cómo se enlazan alertas y flujos

Una alerta agregada se forma con los flujos de su ventana, y un ataque largo sigue produciendo flujos marcados durante el enfriamiento. Para reunir **todos** los flujos de una alerta, el backend une dos conjuntos:

1. los flujos cuyo `flow_id` está en el `flow_ids` de la alerta, y
2. los flujos de `alerts.flows.jsonl` que traen el `alert_id` de la alerta.

Cuándo lleva `alert_id` un flujo marcado:

- **Sí lo lleva** si disparó la alerta (ese flujo también figura en `flow_ids`) o si llegó durante su enfriamiento.
- **No lo lleva** si no entra en ninguna alerta (por ejemplo, un flujo suelto por debajo del umbral de agregación) o si solo formó parte de una ventana que disparó más tarde: en ese caso el flujo se escribió antes de que existiera la alerta, y se enlaza solo por el `flow_ids` de la alerta.

Un mismo flujo puede aparecer en los dos conjuntos. La unión no debe duplicarlo.

Cada `flow_id` de `alerts.flows.jsonl` y `alerts.lowconf.jsonl` debería tener su línea en `traffic.flows.jsonl`, pero no hay un orden garantizado entre ficheros: un flujo marcado puede llegar antes que su línea de tráfico. Y si la escritura del tráfico falla (disco lleno, por ejemplo), el detector sigue escribiendo alertas y esa línea de tráfico no llega nunca. El backend no puede exigir que exista.

## Lo que hay que saber de los datos

- **La orientación es la misma en todos los ficheros**: `src` es el cliente y `dst` el servidor, con la misma regla en alertas y en tráfico. Si el detector intercambia los extremos de un flujo (porque nfstream lo vio empezar por un paquete del servidor), también intercambia las MACs, los bytes y los paquetes. Así `src2dst` siempre significa "del cliente al servidor".
- **Las MACs solo identifican dispositivos de la LAN.** El PC hace de router, así que en un flujo con una IP externa (de Internet) la MAC de ese extremo es la del propio PC, no la del servidor remoto. Para el inventario, usar solo las MACs de IPs de `NIDS_LAN_SUBNET`.
- **Los flujos largos vienen en trozos.** nfstream corta un flujo largo cada 120 s y emite cada trozo como un flujo aparte, con su `flow_id` y sus propios bytes (`expiration` = `"corte"`). Sumar las líneas da el total correcto, sin contar nada dos veces.
- **Retraso.** Un flujo se escribe cuando termina: tras 15 s sin paquetes o al cortarse a los 120 s. Por eso los datos y las alertas llegan con unos 15 a 30 s de retraso respecto al tráfico real.
- **El DNS cifrado no aparece.** El laboratorio redirige a `dnsmasq` (el servidor DNS y DHCP de la red del laboratorio) todas las consultas DNS normales (puerto 53), aunque el dispositivo use otro servidor como `8.8.8.8`. Pero el DNS cifrado (DoT, en el puerto 853, y DoH, sobre HTTPS) no se puede redirigir ni leer. Los dispositivos que lo usan no aparecen en `dns.jsonl`, aunque su tráfico sí está en `traffic.flows.jsonl`. El top de dominios es, por tanto, incompleto.
- **Campos desconocidos.** Los esquemas permiten campos adicionales. El backend ignora los que no conozca.

## Reglas de lectura

- **Los ficheros solo crecen por el final.** Nadie edita ni borra líneas ya escritas. El backend guarda hasta qué posición ha leído cada fichero y, cada segundo, lee lo nuevo.
- **La última línea puede estar a medias.** El detector puede estar escribiéndola en ese momento. Una línea solo está completa cuando termina en salto de línea (`\n`). Si no, se deja para la siguiente lectura.
- **Un fichero puede truncarse o sustituirse.** Entre sesiones, el usuario puede apartar los ficheros (renombrarlos o moverlos) y el detector crea otros nuevos con el mismo nombre. `nids.fakedata` también reescribe los suyos al generar de nuevo. El backend debe detectarlo (por ejemplo, el fichero mide menos que la posición guardada, o ha cambiado su número de inodo, el identificador del fichero en el disco) y empezar a leerlo desde el principio.
- **Leer dos veces no duplica nada (idempotencia).** Releer un fichero desde el principio es normal (tras sustituirlo, tras reiniciar el backend). Las alertas se identifican por `alert_id` y los flujos por `flow_id`. `dns.jsonl` y `leases.jsonl` no tienen id: ahí la protección es la posición guardada por fichero.
- **Una línea inválida no para la ingesta.** Si una línea no es JSON o no cumple el esquema, se registra en el log del backend y se salta.
- **Ficheros antiguos.** Las sesiones de la Fase 1 no tienen `alert_id` ni `flow_id` y no se ingieren.

## Versionado

- La versión actual es `v1`, en `contract/v1/`.
- `v1` **se amplía, pero nunca se rompe**: se pueden añadir campos nuevos, nunca quitar ni renombrar los que hay ni cambiar su significado.
- Un cambio incompatible va a una carpeta nueva, `contract/v2/`, y necesita la aprobación de detección y de backend en el mismo Pull Request (ver [guia-git.md](guia-git.md)).

## Cómo validar un directorio

```bash
uv run python -m nids.contract check data/sample
```

Comprueba, línea a línea, cada fichero del contrato que exista en el directorio. Resultado esperado: una línea por fichero presente, por ejemplo `alerts.jsonl: 4 líneas OK`, y código de salida 0. Si una línea no cumple el esquema, dice el fichero, el número de línea y el campo, y sale con código 1. Los ficheros que no existen se saltan sin avisar, así que hay que comprobar que salen los seis.

Con los ejemplos del repositorio:

```bash
uv run python -m nids.contract check contract/v1/examples
```

Desde Rust, los mismos ficheros `*.schema.json` se pueden comprobar con la librería `jsonschema` (ver [guia-backend.md](guia-backend.md)).
