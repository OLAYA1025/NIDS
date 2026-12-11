# Validación en vivo del NIDS

Esta guía explica cómo comprobar que el detector avisa cuando hay ataques y cuántas falsas alarmas da con tráfico normal. Los pasos los ejecutas tú. Los agentes no ejecutan la red ni los ataques.

## Qué vas a probar

El PC hace de punto de acceso Wi-Fi y de router. Un programa (`nids.live`) mira el tráfico que pasa por la LAN del laboratorio, `br-nids`, y clasifica cada conexión como normal o como ataque. Los avisos de ataque se escriben en `alerts.jsonl`.

Como no tienes un segundo ordenador, el "atacante" es una **zona de red aislada** dentro de tu propio PC. Linux la llama *network namespace* (en esta guía, `atk`). Desde `atk` lanzas herramientas de prueba contra el propio PC, en la IP `192.168.50.1`. Solo atacas tu equipo. Nunca atacas equipos de terceros ni de Internet.

Términos que vas a leer:

- **Flujo**: una conversación entre dos equipos (quién habló con quién, cuántos paquetes y bytes, cuánto duró). El detector no mira paquetes sueltos, mira flujos.
- **Modelo** (`artifacts/best_cap_lat.pt`, el recomendado; antes `artifacts/best_cap.pt` o `artifacts/best.pt`): el fichero con lo que la red neuronal aprendió del dataset. Es una *red neuronal* (un programa de aprendizaje profundo, *deep learning*) entrenada en CPU.
- **Confianza**: un número entre 0 y 1 que dice cuánta seguridad tiene el modelo en su respuesta. El umbral por defecto es 0,8.
- **Alerta por flujo**: el modelo marca un flujo concreto como ataque con confianza igual o mayor que el umbral.
- **Alerta agregada** (la que de verdad avisa de un ataque): un resumen de muchas alertas por flujo. Se emite cuando un mismo equipo produce al menos **20 flujos de la misma clase en 60 segundos** (o cuando al menos 3 equipos distintos atacan al mismo destino con la misma clase). La razón: un flujo suelto dice poco. El móvil, navegando normal, produce de vez en cuando algún flujo raro que el modelo confunde con un ataque (como mucho unos 7 por minuto en las pruebas). Un ataque real produce cientos o miles de flujos en poco tiempo. Contar flujos parecidos en una ventana de tiempo separa una cosa de la otra. La fuerza bruta (`FuerzaBruta`) tiene su propio umbral, porque `hydra` es más lento: **10 flujos en 120 segundos**, contados por pareja de atacante y equipo atacado (muchos intentos contra el mismo objetivo).
- **Atacante**: en cada alerta, el atacante es el *cliente* de la conexión, el extremo que usa un puerto alto temporal (*puerto efímero*, 32768 o más) que el sistema asigna al conectarse. El otro extremo, con un puerto de servicio (80, 2222...), es el atacado.
- **Idle timeout**: si una conexión lleva 15 segundos sin actividad, se da por cerrada y se evalúa. Por eso las alertas aparecen con retraso. Espera siempre al menos 30 segundos tras cada ataque antes de mirar las alertas.

El detector escribe tres ficheros:

| Fichero | Qué contiene |
|---|---|
| `alerts.jsonl` | Alertas agregadas: un ataque, una línea. Es el que hay que mirar primero. |
| `alerts.flows.jsonl` | Todas las alertas por flujo (el detalle de cada flujo marcado). |
| `alerts.lowconf.jsonl` | Flujos que el modelo cree sospechosos pero con confianza menor que el umbral. |

Para el panel web de la Fase 2, el detector se arranca con `--out-dir data/live` en lugar de `--alerts`: escribe esos tres ficheros en `data/live/` y uno más, `traffic.flows.jsonl`, con **todo** el tráfico (también el normal). Otro programa, `nids.collect`, escribe allí las consultas DNS (`dns.jsonl`) y los dispositivos conectados (`leases.jsonl`). Esos seis ficheros forman el *contrato* con el backend del panel, descrito en [docs/fase2/contrato.md](fase2/contrato.md). El paso 4 explica cómo arrancarlo.

El tráfico multicast, broadcast e IGMP (avisos automáticos de la red local, como mDNS o la búsqueda de impresoras) no se clasifica. Ningún ataque de los que conoce el modelo usa ese tráfico, y en las pruebas era una fuente de falsas alarmas.

## Requisitos previos

### 1. Modelo entrenado

Necesitas el fichero `artifacts/best_cap_lat.pt`. Se crea entrenando con el dataset CIC-IDS2017, que se prepara siguiendo [docs/dataset-howto.md](dataset-howto.md). Con los datos ya procesados, entrena el modelo recomendado:

```bash
uv run python -m nids.train --cap-packet-size --augment-latency
```

Crea `best_cap_lat.pt` (y el informe `report_comparison_cap_lat.md`). Las dos opciones hacen esto:

- `--cap-packet-size`: limita las medidas de tamaño de paquete a 1514 bytes, porque el dataset tiene "super-paquetes" que en vivo no aparecen (requisito 4).
- `--augment-latency`: durante el entrenamiento, en cada *época* (cada pasada completa del modelo por los datos de entrenamiento) se elige al azar más o menos la mitad de los flujos que tienen respuesta y se les suma un retraso de red simulado, distinto cada vez, entre 0,1 y 300 milisegundos. Es un *aumento de datos* (*data augmentation*): modificar los ejemplos de entrenamiento para que el modelo vea variantes que el dataset no tiene. Así aprende que un escaneo es un escaneo aunque la víctima tarde en contestar. El test no se modifica. Ver "Resultados de calibración" al final.

Los modelos anteriores siguen sirviendo para comparar: `uv run python -m nids.train --cap-packet-size` crea `best_cap.pt` (el recomendado hasta la Fase 1c) y `uv run python -m nids.train` crea `best.pt` (sin tope). El apartado "Entrenar" de [docs/dataset-howto.md](dataset-howto.md) explica las variantes. Si se queda sin memoria (el PC va muy lento o el proceso muere con `Killed`), repite añadiendo `--max-rows-per-class 300000`.

Comprueba que existe:

```bash
ls -lh artifacts/best*.pt
```

Resultado esperado: una línea por modelo con el fichero y su tamaño. Si dice `No such file`, no sigas: falta entrenar.

En esta guía los comandos usan `artifacts/best_cap_lat.pt`, el modelo recomendado (red residual entrenada con `--cap-packet-size --augment-latency`; ver "Resultados de calibración" al final). La alternativa anterior es `artifacts/best_cap.pt`: escribe esa ruta en su lugar si quieres comparar. El modelo recuerda si se entrenó con tope y lo aplica solo. El retraso simulado solo se usa al entrenar; en vivo no se aplica nada.

### 2. Herramientas de ataque

Comprueba que tienes todas las herramientas:

```bash
command -v nmap hping3 hydra slowhttptest jq sshd ethtool
```

Resultado esperado: siete rutas. Si falta alguna, instálala con el gestor de paquetes de tu distribución:

- Debian o Ubuntu (`apt`): `sudo apt install nmap hping3 hydra slowhttptest jq openssh-server ethtool`
- Fedora (`dnf`): `sudo dnf install nmap hping3 hydra slowhttptest jq openssh-server ethtool`
- Arch (`pacman`), en dos pasos, porque `slowhttptest` no está en los repositorios oficiales sino en el AUR (los paquetes que mantiene la comunidad), y si un paquete no existe `pacman` cancela la instalación entera:

  ```bash
  sudo pacman -S --needed nmap hping hydra jq openssh ethtool
  ```

  En Arch el paquete de `hping3` se llama `hping` (instala el comando `hping3`). Si `pacman` no lo encuentra, búscalo con `pacman -Ss hping`. Después, `slowhttptest` desde el AUR, con `yay` si lo tienes:

  ```bash
  yay -S slowhttptest
  ```

  o, sin `yay`, a mano (no ejecutes `makepkg` con `sudo`; él mismo pide la contraseña para instalar):

  ```bash
  git clone https://aur.archlinux.org/slowhttptest.git && cd slowhttptest && makepkg -si
  ```

`jq` sirve para leer las alertas; si no lo quieres instalar, usa `grep` (ver el paso 8). `ethtool` lo usan los scripts de red para desactivar los offloads (ver el requisito 4); si falta, los scripts avisan y siguen.

### 3. Docker y el reenvío de paquetes

Docker, al arrancar, pone la cadena `FORWARD` de iptables en política `DROP`: bloquea el reenvío de paquetes entre interfaces. Eso afecta a los clientes Wi-Fi que quieran salir a Internet a través del PC. Los ataques de los pasos 6 a 8 **no se ven afectados**, porque van contra el propio PC y no atraviesan el router. Pero el **paso 9** (navegar desde el móvil para medir falsas alarmas) y el criterio de éxito de la Fase 1 "un dispositivo se conecta y navega" **dependen de esto**: sin la solución de abajo, el móvil se conecta a `NIDS-LAB` pero no navega. ufw también bloquea el reenvío; eso se arregla en el paso 2.

Parar Docker (`systemctl stop docker`) **no sirve**: la política `DROP` se queda puesta hasta reiniciar o cambiarla a mano, y `docker.socket` puede volver a arrancar Docker en cuanto algo lo use.

**Solución recomendada: añadir dos reglas en la cadena `DOCKER-USER`.** Docker deja esta cadena para reglas del usuario y la respeta. Estas dos reglas solo permiten el tráfico de la LAN del laboratorio hacia la WAN y sus respuestas:

```bash
sudo iptables -I DOCKER-USER -i br-nids -o enp0s20f0u1u2c2 -j ACCEPT
sudo iptables -I DOCKER-USER -i enp0s20f0u1u2c2 -o br-nids -m conntrack --ctstate RELATED,ESTABLISHED -j ACCEPT
```

Para quitarlas al terminar, usa `-D` en lugar de `-I`:

```bash
sudo iptables -D DOCKER-USER -i br-nids -o enp0s20f0u1u2c2 -j ACCEPT
sudo iptables -D DOCKER-USER -i enp0s20f0u1u2c2 -o br-nids -m conntrack --ctstate RELATED,ESTABLISHED -j ACCEPT
```

Quita las reglas siempre con estos comandos exactos (`-D` borra justo la regla escrita igual). Si las añadiste dos veces, repite el `-D` hasta que diga que la regla no existe.

Alternativa, solo si no usas Docker para nada más: deshabilitarlo (`sudo systemctl disable --now docker.service docker.socket`) y **reiniciar** el PC. Para volver a usarlo: `sudo systemctl enable --now docker.service docker.socket`. Afecta a todos tus contenedores. Ojo: Docker no es el único que bloquea el reenvío. En tu PC, ufw también pone la cadena `FORWARD` en `DROP` (su política de reenvío es `DROP`), así que sin Docker sigue haciendo falta la regla de reenvío de ufw del paso 2.

Con Docker en marcha, las reglas de `DOCKER-USER` de arriba siguen siendo necesarias: la regla de reenvío de ufw del paso 2 no pasa por encima de las cadenas de Docker. Añade también la de ufw; no estorba y sirve si algún día Docker no está arrancado.

Tú decides qué opción usar. Los agentes nunca ejecutan ninguno de estos comandos.

### 4. Offloads de la tarjeta de red

Las tarjetas de red pueden juntar varios paquetes en uno grande al recibir, o dejar que la tarjeta trocee los grandes al enviar (*offloads*: GRO, LRO, GSO, TSO). Con eso activo, el detector vería "paquetes" de hasta 64 KB, mucho más grandes que un paquete normal de Ethernet (1514 bytes como mucho).

Por eso `net-up.sh` desactiva esos offloads en la WAN, en el AP y en `br-nids` (con `ethtool`), y `attacker-ns.sh up` hace lo mismo en el cable virtual del atacante. `net-down.sh` deja la WAN y el AP como estaban: el estado previo se guarda en `/run/nids/offloads`. Si tu tarjeta no permite cambiar alguno, el script avisa y sigue. Con los offloads desactivados la red puede ir un poco más lenta, sin otro efecto.

Curiosamente, parte del dataset CIC-IDS2017 sí se grabó con offloads activos y tiene esos "super-paquetes". Los modelos entrenados con `--cap-packet-size` (`best_cap.pt` y el recomendado, `best_cap_lat.pt`) existen por eso (ver el apartado "Entrenar" de [docs/dataset-howto.md](dataset-howto.md)).

## Pasos

Sigue el orden. Cada paso dice qué deberías ver. Necesitas tres terminales: **A** para el detector, **B** para los servicios de prueba y **C** para los ataques. Si generas datos para el panel (paso 4, "Para el panel"), una cuarta, **D**, para el colector. Todos los comandos se escriben desde la carpeta del proyecto.

### Paso 1. Levantar la red del laboratorio

Terminal C:

```bash
sudo scripts/net-up.sh --pass 'CLAVE_DEL_WIFI_DEL_LAB'
```

Cambia `CLAVE_DEL_WIFI_DEL_LAB` por una contraseña propia de 8 a 63 caracteres. Resultado esperado: al final aparece `Listo: AP 'NIDS-LAB' en wlp0s20f3, LAN 192.168.50.1/24 en br-nids, salida por enp0s20f0u1u2c2.`

Antes verás líneas `+ ethtool -K ... off`, que desactivan los offloads (requisito 4). Algún `AVISO: no se pudo desactivar el offload ...` es normal si la tarjeta no admite ese cambio.

Aviso: mientras el AP esté activo, el PC **deja de conectarse a tu Wi-Fi habitual**. Sigue saliendo a Internet por el cable (WAN).

`net-up.sh` también configura el DNS de la red del laboratorio. El DNS es el servicio que traduce nombres (`www.ejemplo.com`) a IPs, y en esta red lo da `dnsmasq`:

- **Registro de consultas.** `dnsmasq` apunta cada consulta y su respuesta en `/run/nids/dnsmasq.log` (`log-queries=extra`). De ahí saca `nids.collect` el fichero `dns.jsonl` del panel.
- **Redirección del DNS.** Una regla `nft` en la tabla `inet nids` desvía a `dnsmasq` (`192.168.50.1`, puerto 53) toda consulta DNS normal que un dispositivo envíe a otro servidor, por ejemplo a `8.8.8.8`. El dispositivo recibe la respuesta como si viniera del servidor que eligió. Así esas consultas también quedan registradas.
- **El DNS cifrado no se ve.** DoT (DNS sobre TLS, puerto 853) y DoH (DNS sobre HTTPS) van cifrados y no se pueden redirigir ni leer. Muchos móviles y navegadores los usan (en Android, la opción "DNS privado"). Sus consultas no aparecen en `dns.jsonl`, aunque su tráfico sí aparece en `traffic.flows.jsonl`.
- `net-down.sh` quita la regla y borra `/run/nids/dnsmasq.log`.

**Aviso de privacidad.** El registro DNS y `traffic.flows.jsonl` guardan la actividad de quien se conecte a `NIDS-LAB`: qué webs consulta, con quién habla, cuándo y cuántos datos. Si alguien más se conecta (un compañero, un familiar), avísale antes. Estos datos se quedan en tu PC: `data/live/` está en `.gitignore` y no se sube nunca a git.

### Paso 2. Abrir el cortafuegos (ufw) a la LAN del laboratorio

**ufw** es el cortafuegos de tu PC: decide qué tráfico que llega al PC se acepta. En tu equipo está activo con la política de entrada `DROP` (todo lo que no está permitido expresamente se tira sin avisar) y no tiene ninguna regla para `br-nids`. Así, el PC tiraba todo lo que el atacante le enviaba, y probablemente también las peticiones DHCP (pedir una IP) y DNS (traducir nombres) del móvil.

Eso explica el resultado de la primera prueba en vivo. `nmap` no se detectó porque sus sondas no recibían ninguna respuesta, y un escaneo sin respuestas no se parece al del dataset. Las alertas de `hping3` y `slowhttptest` salían por conexiones bloqueadas (un intento de conexión con sus reintentos), no por el ataque en sí.

Terminal C. Mira el estado:

```bash
sudo ufw status verbose
```

Si la primera línea dice `Status: inactive`, ufw está apagado y puedes saltar al paso 3. Si dice `Status: active`, abre la LAN del laboratorio. Esta regla solo acepta tráfico que entra por `br-nids` desde la subred del laboratorio; no abre nada hacia tu red de casa ni hacia Internet:

```bash
sudo ufw allow in on br-nids from 192.168.50.0/24
```

Resultado esperado: `Rule added` (o `Skipping adding existing rule` si ya la habías añadido antes, lo cual está bien). La comprobación de que funciona se hace en el paso 3, cuando ya existe el atacante.

La regla queda guardada aunque reinicies. Se quita en el paso 10, igual que las de abajo. Si en algún momento quieres quitarla a mano:

```bash
sudo ufw delete allow in on br-nids from 192.168.50.0/24
```

**Reenvío hacia Internet (para que el móvil navegue en el paso 9).** La regla anterior solo abre el tráfico dirigido al propio PC. El tráfico que el PC reenvía de la LAN a Internet lo decide otra política de ufw, la de reenvío (*routed*). Mira la línea `Default:` de `sudo ufw status verbose`. Si incluye `deny (routed)`, ufw tira el reenvío y el móvil no navegará. Añade esta regla, que solo deja salir lo que entra por `br-nids` hacia la WAN:

```bash
sudo ufw route allow in on br-nids out on enp0s20f0u1u2c2
```

Resultado esperado: `Rule added`. Las respuestas de Internet hacia el móvil no necesitan regla propia: ufw ya acepta las respuestas a conexiones abiertas. Si usas Docker, mantén también las reglas de `DOCKER-USER` del requisito 3. Para quitarla a mano:

```bash
sudo ufw route delete allow in on br-nids out on enp0s20f0u1u2c2
```

**Si el móvil no recibe IP.** Al pedir IP (DHCP), el móvil aún no tiene dirección: envía desde `0.0.0.0` a `255.255.255.255`, y la regla `from 192.168.50.0/24` no lo cubre. Si el móvil se queda en "Obteniendo dirección IP", añade:

```bash
sudo ufw allow in on br-nids to any port 67 proto udp
```

Y para quitarla:

```bash
sudo ufw delete allow in on br-nids to any port 67 proto udp
```

### Paso 3. Crear el atacante

Terminal C:

```bash
sudo scripts/attacker-ns.sh up
```

Resultado esperado: `Listo: namespace atk con 192.168.50.200/24 en br-nids, puerta de enlace 192.168.50.1.`

Comprobación de conectividad:

```bash
sudo ip netns exec atk ping -c 2 192.168.50.1
```

Resultado esperado: dos respuestas (`2 received`). Si falla, para y revisa los pasos 1 y 2.

Comprobación de que ufw ya no tira los paquetes (es un escaneo corto de 100 puertos contra tu PC; el detector aún no está en marcha):

```bash
sudo ip netns exec atk nmap -sS -p 1-100 192.168.50.1
```

Resultado esperado: `Not shown: ... closed tcp ports` o puertos marcados `closed` (alguno `open` es normal si tienes servicios escuchando, como SSH en el 22). Si salen como `filtered`, ufw sigue bloqueando: revisa el paso 2 antes de seguir, porque con `filtered` los ataques no se detectan bien.

### Paso 4. Arrancar el detector

Antes de arrancar, aparta las alertas de pruebas anteriores. El detector añade líneas al final de los ficheros y no borra nada, así que sin este paso los conteos mezclarían sesiones. Si un fichero no existe, el comando dirá `No such file` y no pasa nada:

```bash
mv alerts.jsonl alerts.anterior.jsonl
mv alerts.flows.jsonl alerts.flows.anterior.jsonl
mv alerts.lowconf.jsonl alerts.lowconf.anterior.jsonl
```

Terminal A. La captura de paquetes necesita permisos de administrador, por eso usa `sudo`:

```bash
sudo .venv/bin/python -m nids.live --source br-nids --model artifacts/best_cap_lat.pt --alerts alerts.jsonl
```

(Alternativa anterior, para comparar: `--model artifacts/best_cap.pt`.)

Resultado esperado: el programa se queda esperando sin salir y muestra mensajes de arranque. Cada alerta agregada aparece también en esta terminal, con una línea así (ejemplos, no son datos reales):

```
[ATAQUE] 2026-12-02T10:15:42.120Z PortScan desde 192.168.50.200: 20 flujos en 60s (confianza media 0.97, puertos 1, 2, 3, 4, 5, 6, 7, 8, 9, 10)
[ATAQUE] 2026-12-02T10:21:03.480Z FuerzaBruta desde 192.168.50.200 contra 192.168.50.1: 10 flujos en 120s (confianza media 0.95, puertos 2222)
```

En las alertas de `FuerzaBruta` se muestra también el equipo atacado ("contra ..."), porque se cuentan por pareja de atacante y objetivo.

Las alertas por flujo no se muestran en pantalla (serían cientos por ataque); van a `alerts.flows.jsonl`. No cierres esta terminal hasta el paso 10.

Opciones de la agregación, por si las necesitas (los valores por defecto sirven para esta guía):

- `--agg-window 60`: duración de la ventana, en segundos.
- `--agg-min-flows 20`: flujos de la misma clase necesarios dentro de la ventana para emitir una alerta agregada.
- `--agg-class CLASE=VENTANA:FLUJOS`: ventana (en segundos) y número de flujos propios de una clase. Se puede repetir para varias clases. Por defecto ya está `FuerzaBruta=120:10`. Por ejemplo, `--agg-class FuerzaBruta=120:20` pide 20 flujos de fuerza bruta en 120 s. **Ojo:** `--agg-window` y `--agg-min-flows` no cambian `FuerzaBruta`, que tiene su propio ajuste; para cambiarlo usa `--agg-class`.
- `--flows RUTA`: dónde guardar las alertas por flujo (por defecto, `alerts.flows.jsonl` junto a `alerts.jsonl`).

**Para el panel (Fase 2): `--out-dir` y el colector.** Si vas a generar datos para el backend del panel, antes de arrancar nada aparta la carpeta de la sesión anterior, con el detector y el colector todavía parados. Igual que con `alerts.jsonl`, los dos añaden líneas al final de los ficheros, así que sin este paso la sesión nueva se mezcla con la anterior. (`sesiones/` está en `.gitignore`; si `data/live` no existe, el comando dirá `No such file` y no pasa nada.)

```bash
mkdir -p sesiones && sudo mv data/live "sesiones/live-$(date +%Y%m%d-%H%M)"
```

Después arranca el detector así, en lugar del comando de arriba (terminal A):

```bash
sudo .venv/bin/python -m nids.live --source br-nids --model artifacts/best_cap_lat.pt --out-dir data/live
```

Escribe en `data/live/` los ficheros `alerts.jsonl`, `alerts.flows.jsonl`, `alerts.lowconf.jsonl` y `traffic.flows.jsonl`, con los nombres fijos del contrato. Con `--out-dir` no se admiten `--flows` ni `--lowconf`; las demás opciones son las mismas. Las alertas se ven en pantalla igual que antes; en los comandos de los pasos 8 y 9, cambia `alerts.jsonl` por `data/live/alerts.jsonl` (y lo mismo con los otros dos ficheros). Si la escritura de `traffic.flows.jsonl` falla (por ejemplo, disco lleno), el detector lo avisa y sigue con las alertas.

En una terminal nueva (**D**), arranca el colector de DNS y DHCP. También necesita `sudo`, porque `/run/nids/` solo lo puede leer root:

```bash
sudo .venv/bin/python -m nids.collect --out-dir data/live
```

Resultado esperado: `Colector: /run/nids/dnsmasq.log y /run/nids/dnsmasq.leases -> data/live (Ctrl-C para parar)` y el programa se queda esperando. Escribe `dns.jsonl` (una línea por consulta DNS) y `leases.jsonl` (una línea por cada dispositivo que recibe, renueva o pierde su IP; al arrancar, una por cada dispositivo ya conectado). Por defecto empieza a leer el registro DNS desde el final; para incluir las consultas de antes de arrancarlo, añade `--from-start`. El colector y el detector son independientes: puedes arrancar uno sin el otro. No cierres esta terminal hasta el paso 10.

Los ficheros de `data/live/` se crean con permisos de lectura para todos, así que tu usuario y el backend los pueden leer aunque los escriba un proceso con `sudo`.

### Paso 5. Arrancar los servicios de prueba

Los ataques necesitan algo a lo que atacar en el PC. Hay dos servicios, y los dos escuchan **solo** en la IP `192.168.50.1` (la LAN del laboratorio). No quedan abiertos a tu red de casa.

Terminal B, servidor web de prueba:

```bash
python3 -m http.server 8080 --bind 192.168.50.1
```

Resultado esperado: `Serving HTTP on 192.168.50.1 port 8080 ...`

Terminal B2 (una pestaña nueva), servidor SSH temporal en el puerto 2222:

```bash
sudo mkdir -p /run/sshd
sudo "$(command -v sshd)" -D -p 2222 -o ListenAddress=192.168.50.1 -o PasswordAuthentication=yes \
    -o PerSourcePenalties=no -o MaxStartups=100
```

`ListenAddress=192.168.50.1` hace que solo escuche en la LAN del laboratorio. Las dos últimas opciones desactivan las protecciones de OpenSSH 9.8 o posterior (la versión de Arch) que bloquean a quien falla muchas contraseñas seguidas; sin ellas, el servidor cortaría a `hydra` a los pocos intentos y no habría ataque que detectar. Este servidor temporal no usa tu configuración normal de SSH y desaparece al pararlo. Si tu OpenSSH es anterior a 9.8 y dice que `PerSourcePenalties` es una opción desconocida, quita `-o PerSourcePenalties=no`. Si `command -v sshd` no imprime nada (en algunas distribuciones `sshd` está en `/usr/sbin`, fuera de la ruta de tu usuario), escribe la ruta a mano: `sudo /usr/sbin/sshd ...`.

Resultado esperado: el programa se queda esperando sin salir. Si dice que faltan claves de servidor, crea las claves con `sudo ssh-keygen -A` y repite. Se detiene con `Ctrl+C`. No crea ninguna cuenta de usuario.

Comprobación desde el atacante (terminal C):

```bash
sudo ip netns exec atk curl -s -o /dev/null -w "%{http_code}\n" http://192.168.50.1:8080/
```

Resultado esperado: `200`. Si se queda colgado y acaba sin código, ufw sigue bloqueando (paso 2).

Crea también la lista de contraseñas de prueba para el ataque de fuerza bruta. Es un fichero de 200 líneas (`pass1`, `pass2`, ..., `pass200`) en `/tmp`, que se borra solo al reiniciar. Hacen falta bastantes intentos para que el ataque se parezca a los del dataset:

```bash
seq -f 'pass%g' 1 200 > /tmp/wordlist-lab.txt
```

### Paso 6. Lanzar los ataques

Todos se lanzan desde el namespace `atk` (terminal C), así el tráfico sale del atacante y entra por el bridge. Haz **un ataque cada vez** y espera al paso 7 entre uno y otro. Espera además **al menos 60 segundos** entre dos ataques de la misma clase (**120 segundos** si es `FuerzaBruta`): tras una alerta agregada, ese atacante no vuelve a generar otra de esa clase durante una ventana (en `FuerzaBruta`, la ventana se aplica por pareja de atacante y objetivo, así que el mismo atacante sí puede dar otra alerta contra un objetivo distinto), para que un ataque largo no dé decenas de alertas repetidas.

**6.1. Escaneo de puertos (PortScan).** Revisa los puertos 1 a 1000 del PC con un escaneo SYN:

```bash
sudo ip netns exec atk nmap -sS -p 1-1000 192.168.50.1
```

Resultado esperado: una lista de puertos, la mayoría `closed`, y el aviso de que el escaneo ha terminado. Dura unos segundos.

**6.2. Denegación de servicio lenta (DoS).** Abre 500 conexiones HTTP y las mantiene abiertas enviando cabeceras muy despacio, lo que agota el servidor web. Dura unos 2 minutos:

```bash
sudo ip netns exec atk slowhttptest -c 500 -H -i 10 -r 100 -l 120 -u http://192.168.50.1:8080/
```

Resultado esperado: un informe al final con el estado de las conexiones. El servidor puede seguir respondiendo, y eso no es un fallo de la prueba. En `alerts.jsonl` debe aparecer una alerta agregada desde `192.168.50.200` contra el puerto 8080, pero **la clase puede salir `FuerzaBruta` o `DoS`**: el modelo confunde este ataque con una fuerza bruta (ver "Limitaciones").

**6.3. Fuerza bruta contra SSH (FuerzaBruta).** Prueba las contraseñas de la lista contra el usuario `nidstest`, que **no existe**. Por eso todos los intentos fallan, que es lo que queremos:

```bash
sudo ip netns exec atk hydra -l nidstest -P /tmp/wordlist-lab.txt -s 2222 -t 4 ssh://192.168.50.1
```

Resultado esperado: al final, un mensaje con `0 valid password` (ninguna contraseña válida encontrada).

**6.4. Inundación ligera de paquetes SYN (prueba de contraste).** Envía 20.000 paquetes SYN al puerto 8080 a un ritmo controlado (uno cada milisegundo, unos 20 segundos). **No uses `--flood`**: satura el PC sin límite.

```bash
sudo ip netns exec atk hping3 -S -p 8080 -i u1000 -c 20000 192.168.50.1
```

Resultado esperado: un resumen con los paquetes enviados. Nota: el dataset CIC-IDS2017 no incluye una inundación SYN etiquetada como tal, así que el modelo no conoce este ataque. En las pruebas sale como `PortScan` (el parecido más cercano que conoce: muchos SYN sin conexión completa). Es informativo, no un criterio de éxito.

**6.5. Escaneo de puertos contra el móvil.** Este es el caso que motivó la Fase 1c: un escaneo contra un móvil por Wi-Fi, que contesta mucho más lento que un equipo por cable. Con el modelo recomendado ya se detecta en vivo (ver "Resultados de calibración"). Solo contra **tu** móvil, conectado a `NIDS-LAB`.

Primero busca la IP del móvil en la lista de equipos que recibieron IP de la red del laboratorio:

```bash
sudo cat /run/nids/dnsmasq.leases
```

Resultado esperado: una línea por equipo con la hora, la MAC, la IP (entre `192.168.50.50` y `192.168.50.150`) y el nombre. Usa la IP de tu móvil en lugar de `IP_MOVIL`:

```bash
sudo ip netns exec atk nmap -sS -p 1-1000 IP_MOVIL
```

Resultado esperado del escaneo: una lista de puertos, casi todos `closed` o `filtered`; puede tardar más que contra el PC. Resultado esperado en `alerts.jsonl` (paso 8): 1 alerta agregada `PortScan` desde `192.168.50.200`. Anota el resultado en la tabla de resultados, en la fila "Escaneo al móvil".

### Paso 7. Esperar antes de mirar

Espera **al menos 30 segundos** después de cada ataque. El detector evalúa una conexión cuando lleva 15 segundos sin actividad. Si miras antes, verás menos alertas de las reales.

### Paso 8. Leer las alertas

**Alertas agregadas (`alerts.jsonl`).** Terminal C, resumen por clase:

```bash
jq -r '.label' alerts.jsonl | sort | uniq -c
```

Resultado esperado: una línea por clase con su número de alertas agregadas, por ejemplo `      1 PortScan`. Si no tienes `jq`, usa:

```bash
grep -o '"label": "[A-Za-z]*"' alerts.jsonl | sort | uniq -c
```

Para verlas enteras, una por línea:

```bash
jq -c . alerts.jsonl
```

Cada alerta agregada tiene esta forma (el ejemplo no es un dato real):

```json
{"ts": "2026-12-02T10:15:42.120Z", "type": "agregada", "label": "PortScan", "role": "origen", "ip": "192.168.50.200", "flows": 24, "confidence": 0.9712, "first_ts": "2026-12-02T10:15:20.004Z", "last_ts": "2026-12-02T10:15:42.120Z", "dst_ports": [1, 2, 3, 4, 5, 6, 7, 8, 9, 10], "peers": 1}
```

Con `--out-dir`, cada alerta lleva además `alert_id` y `flow_ids` (ver [el contrato](fase2/contrato.md)).

Cómo leerla:

- `label`: la clase de ataque detectada.
- `role` e `ip`: si `role` es `origen`, `ip` es el equipo que ataca (aquí, el atacante `192.168.50.200`). Si es `destino`, `ip` es el equipo atacado por varios orígenes a la vez (típico de un DDoS).
- `target` (solo en `FuerzaBruta`): el equipo atacado, por ejemplo `"target": "192.168.50.1"`. La fuerza bruta se cuenta por pareja de atacante y objetivo.
- `flows`: cuántos flujos de esa clase se juntaron para emitir la alerta (como mínimo 20, el valor por defecto de `--agg-min-flows`; 10 en `FuerzaBruta`).
- `confidence`: la confianza media del modelo en esos flujos.
- `first_ts` y `last_ts`: cuándo empezó y acabó ese grupo de flujos (hora UTC). `ts` es el momento en que se emitió la alerta.
- `dst_ports`: los puertos de destino que tocaron esos flujos (ordenados de menor a mayor; si hay más de 10, solo los 10 más bajos). En un escaneo verás muchos puertos distintos; en un ataque a un servicio, uno solo (8080 o 2222).
- `peers`: con cuántos equipos distintos habló: destinos distintos si `role` es `origen`, orígenes distintos si es `destino`.

**Alertas por flujo (`alerts.flows.jsonl`).** Es el detalle: una línea por flujo marcado como ataque con confianza alta. Sirve para entender una alerta agregada o para ver ataques que no llegaron al umbral de agregación de su clase. Resumen por clase:

```bash
jq -r '.label' alerts.flows.jsonl | sort | uniq -c
```

Cada línea tiene esta forma (ejemplo):

```json
{"ts": "2026-12-02T10:15:21.114Z", "src_ip": "192.168.50.200", "src_port": 51234, "dst_ip": "192.168.50.1", "dst_port": 80, "protocol": 6, "label": "PortScan", "confidence": 0.9731}
```

Lectura: `src_ip` es el cliente de la conexión, es decir, el atacante (el extremo con puerto efímero, 32768 o más), `dst_ip` el equipo atacado, `dst_port` el puerto tocado y `label` la clase detectada. El detector corrige el orden cuando un trozo de conexión empieza con un paquete del servidor; antes de la Fase 1c esos trozos salían con la víctima como origen.

**Sospechosos de confianza baja (`alerts.lowconf.jsonl`).** Si el modelo cree que un flujo es un ataque, pero con una confianza menor que el umbral (0,8 por defecto), el flujo no cuenta para la agregación. Va a `alerts.lowconf.jsonl`, con el mismo formato que las alertas por flujo. Mírala para entender qué duda tiene el modelo:

```bash
jq -r '.label' alerts.lowconf.jsonl | sort | uniq -c
```

Si un ataque aparece solo aquí, el modelo lo ve sospechoso pero no lo confirma. Anótalo en la tabla de resultados.

**Resultados esperados:**

| Ataque | Comando | Resultado esperado en `alerts.jsonl` | Si no aparece |
|---|---|---|---|
| Escaneo de puertos | 6.1 `nmap -sS` | 1 alerta agregada `PortScan` desde `192.168.50.200` | Mira `alerts.flows.jsonl` y revisa el paso 2 (ufw) |
| Denegación lenta | 6.2 `slowhttptest` | Detectado como ataque: 1 alerta agregada desde `192.168.50.200`, puerto 8080; la clase puede salir `FuerzaBruta` o `DoS` | Mira `alerts.flows.jsonl` y `alerts.lowconf.jsonl` |
| Fuerza bruta SSH | 6.3 `hydra` | 1 alerta agregada `FuerzaBruta` desde `192.168.50.200` contra `192.168.50.1`, puerto 2222 | Busca `FuerzaBruta` en `alerts.flows.jsonl` y anota cuántos flujos hubo |
| Inundación SYN | 6.4 `hping3` | Sale como `PortScan` (informativo) | Anota lo que salga |
| Escaneo al móvil | 6.5 `nmap -sS` al móvil | 1 alerta agregada `PortScan` desde `192.168.50.200` | Mira `alerts.flows.jsonl` y `alerts.lowconf.jsonl` |
| Tráfico normal | paso 9, móvil 15 min | 0 alertas agregadas | Ver paso 9 |

El criterio de éxito de la práctica es que el escaneo (al PC y al móvil) dé una alerta agregada `PortScan`, la fuerza bruta una `FuerzaBruta`, la denegación lenta una alerta agregada (de clase `FuerzaBruta` o `DoS`, por la limitación conocida) y que el móvil navegando no dé ninguna. Si alguna clase no aparece, no la des por buena. Anota qué se detectó y qué no en la tabla de resultados (ver al final).

Un mismo ataque puede dar, además de la alerta esperada, una alerta agregada de otra clase desde el mismo origen. Pasa cuando 20 o más de sus flujos se clasifican mal; por ejemplo, las conexiones que el PC rechaza pueden parecer `DoS` durante un escaneo. Eso cuenta como un error de clasificación, no como un ataque sin detectar. Anótalo en la columna "Notas" de la tabla de resultados.

### Paso 9. Falsas alarmas con tráfico normal

Una **falsa alarma** es una alerta de ataque cuando el tráfico era normal. Esta sesión nueva con el móvil es la comprobación independiente: el umbral de 20 flujos se eligió mirando `movil.pcap`, así que las 0 alertas de ese fichero son un resultado algo optimista. Para medirlas:

1. Conecta el móvil a la Wi-Fi `NIDS-LAB` con la contraseña del paso 1.
2. Anota cuántas líneas tienen los ficheros: `wc -l alerts.jsonl alerts.flows.jsonl`. Esos números son el punto de partida.
3. Durante **15 minutos** navega por varias webs y reproduce un vídeo.
4. Espera 30 segundos y vuelve a contar: `wc -l alerts.jsonl alerts.flows.jsonl`.
5. La diferencia en `alerts.jsonl` son las falsas alarmas de ese rato. **Lo esperado es 0.** La diferencia en `alerts.flows.jsonl` son flujos sueltos mal clasificados; es normal que haya algunos (en la prueba con `movil.pcap` fueron unos 2,7 por minuto, medidos antes del filtro de tráfico local), y para eso está la agregación.

Si el móvil no recibe IP, revisa la regla de DHCP del paso 2. Si recibe IP pero no navega, revisa la regla de reenvío del paso 2 (`ufw route allow ...`) y, si usas Docker, las reglas de `DOCKER-USER` del requisito 3.

Si hay alertas agregadas falsas, hay dos ajustes. Para el detector (`Ctrl+C` en la terminal A) y arráncalo con uno de ellos:

- Pedir más flujos por alerta agregada, por ejemplo 50:

  ```bash
  sudo .venv/bin/python -m nids.live --source br-nids --model artifacts/best_cap_lat.pt --alerts alerts.jsonl --agg-min-flows 50
  ```

- Subir el umbral de confianza, por ejemplo a 0,9, para que cuenten menos flujos:

  ```bash
  sudo .venv/bin/python -m nids.live --source br-nids --model artifacts/best_cap_lat.pt --alerts alerts.jsonl --threshold 0.9
  ```

Los dos reducen las falsas alarmas, pero también pueden ocultar ataques pequeños. `--agg-min-flows` no afecta a `FuerzaBruta`; si las falsas alarmas son de esa clase, usa `--agg-class FuerzaBruta=120:20` (o el número que necesites). Anota los valores que usaste.

Registra los resultados en `artifacts/live_results.md` (créalo si no existe). Añade un apartado con la fecha, la duración, el número de alertas agregadas y por flujo antes y después, las clases, el umbral, `--agg-min-flows` y `--agg-class` usados. No los escribas en `artifacts/report_comparison.md`: cada entrenamiento sobrescribe ese fichero y se perderían.

### Paso 10. Apagar todo

Haz los pasos en este orden:

1. Terminal A: detén el detector con `Ctrl+C`. Si usaste el colector, detenlo también con `Ctrl+C` en la terminal D. Al salir, el detector imprime una línea JSON con los contadores:
   - `flows`: flujos clasificados.
   - `flow_alerts`: alertas por flujo (líneas nuevas en `alerts.flows.jsonl`).
   - `alerts`: alertas agregadas (líneas nuevas en `alerts.jsonl`).
   - `lowconf`: sospechosos de confianza baja.
   - `dropped`: flujos descartados porque el modelo no daba abasto (debería ser 0).
   - `out_of_scope`: flujos multicast, broadcast o IGMP, que no se clasifican.
   Si arrancaste con `--out-dir data/live`, comprueba los ficheros del contrato (sin `sudo`):

   ```bash
   uv run python -m nids.contract check data/live
   ```

   Resultado esperado: seis líneas, una por fichero, como `traffic.flows.jsonl: 12345 líneas OK`, y en `dns.jsonl` un número mayor que 0 si navegaste con el móvil. Los ficheros que no existen se saltan sin avisar: si falta alguno de los seis, revisa que el detector y el colector estuvieran en marcha. Si dice `JSON inválido` en la última línea de un fichero, es que lo comprobaste mientras se escribía; repítelo con los dos programas parados. Para ver algunos dominios: `jq -r '.qname' data/live/dns.jsonl | sort | uniq -c | sort -rn | head`.
2. Terminal B y B2: detén el servidor web y el SSH con `Ctrl+C`.
3. Terminal C: elimina el atacante y la red:

   ```bash
   sudo scripts/attacker-ns.sh down
   sudo scripts/net-down.sh
   ```

   Resultado esperado: `Namespace de atacante eliminado.` y `Red NIDS desmontada.`

4. Quita las reglas de ufw del paso 2 (las que añadiste):

   ```bash
   sudo ufw delete allow in on br-nids from 192.168.50.0/24
   sudo ufw route delete allow in on br-nids out on enp0s20f0u1u2c2
   sudo ufw delete allow in on br-nids to any port 67 proto udp
   ```

   Resultado esperado: `Rule deleted` por cada una. Si dice `Could not delete non-existent rule`, esa regla no estaba.

5. Si añadiste las reglas de Docker, quítalas con los comandos `-D` del requisito 3.

Tras `net-down.sh` el PC vuelve a conectarse a tu Wi-Fi habitual. Si no vuelve, espera un momento o reconéctate desde el gestor de redes.

## Prueba de falsas alarmas reproducible con `movil.pcap`

`~/movil.pcap` es una grabación de 23 minutos de uso normal del móvil en el laboratorio. Pasarla por el detector permite medir las falsas alarmas siempre con el mismo tráfico, sin montar la red. No necesita `sudo` para el detector, porque leer un fichero no es capturar de una interfaz. Este fichero nunca se usa para entrenar.

El fichero es del usuario `root` (se grabó con `sudo`). Antes de nada, hazlo tuyo (solo una vez):

```bash
sudo chown "$USER" ~/movil.pcap
```

Después, desde la carpeta del proyecto:

```bash
rm -f /tmp/movil-alerts.jsonl /tmp/movil-alerts.flows.jsonl /tmp/movil-alerts.lowconf.jsonl
uv run python -m nids.live --source ~/movil.pcap --model artifacts/best_cap_lat.pt --alerts /tmp/movil-alerts.jsonl
```

El `rm -f` borra los resultados de una prueba anterior, porque el detector añade líneas al final. El detector termina solo al acabar el fichero (tarda unos minutos) e imprime la línea JSON de contadores del paso 10.

Resultado esperado: `"alerts": 0` en esa línea, es decir, ninguna alerta agregada, y `/tmp/movil-alerts.jsonl` vacío. `"flow_alerts"` puede ser mayor que 0: son flujos sueltos mal clasificados que la agregación descarta. Si `"alerts"` es mayor que 0, mira `jq -c . /tmp/movil-alerts.jsonl` y anótalo. Repite la prueba con `artifacts/best_cap.pt` si quieres comparar con el modelo anterior.

## Limitaciones

- **Tráfico entre clientes Wi-Fi.** Si dos móviles hablan entre sí dentro del AP, la radio puede reenviar ese tráfico sin pasar por el PC. El detector no lo ve de forma garantizada. Sí ve todo lo que pasa por el PC: Internet, el propio PC como destino y el NAT.
- **Cambio de entorno.** El modelo se entrenó con CIC-IDS2017, grabado en otra red de laboratorio y con otro hardware. Aquí el tráfico llega por un bridge local, con tiempos distintos (por ejemplo, el retraso entre paquetes). Por eso el modelo puede acertar menos que en las pruebas con el dataset. Un resultado malo aquí no prueba que el modelo esté mal entrenado, y uno bueno no garantiza nada frente a ataques reales.
- **Ataques lentos o pequeños.** Un ataque que produce menos de 20 flujos en 60 segundos (10 en 120 segundos contra el mismo equipo, si es `FuerzaBruta`) no da alerta agregada. Sus flujos siguen en `alerts.flows.jsonl`.
- **Denegación lenta (`slowhttptest`): se detecta como ataque, pero la clase no es fiable.** En la última prueba en vivo (`-c 500 -H -i 10 -r 100 -l 120`), el detector avisó unos 10 segundos después de empezar, con el atacante (`192.168.50.200`) y el objetivo (`192.168.50.1:8080`) correctos, pero como `FuerzaBruta`: 115 flujos con confianza de 0,91 a 0,97, y solo 17 flujos `DoS`, por debajo del umbral de 20 de esa clase. En la sesión anterior fue al revés: 23 flujos `DoS` y 71 `FuerzaBruta` con confianza baja. La causa es que, vistos flujo a flujo, los dos ataques se parecen: muchas conexiones cortas de un mismo equipo contra un mismo servicio. Además, el modelo solo conoce el DoS lento tal como aparece en CIC-IDS2017. Allí el ataque original enviaba más despacio que el *idle timeout* de 15 segundos, así que sus conexiones quedaron cortadas en trozos de 1 o 2 paquetes y 0 ms. En nuestro laboratorio, con `-i 10`, cada conexión lenta llega entera (unos 118 segundos y 33 paquetes) y el modelo la ve como tráfico normal; lo que dispara la alerta son las conexiones cortas que el ataque abre y cierra. El aumento de latencia no lo corrige, porque el problema es la forma de la conexión, no el retraso. Arreglo previsto para una fase posterior: *ajuste fino* (*fine-tuning*, una forma de *transfer learning* o aprendizaje por transferencia: seguir entrenando el modelo ya entrenado con pocos datos nuevos) con sesiones etiquetadas de nuestro propio laboratorio, usando unas sesiones para entrenar y otras distintas para evaluar.
- **Inundación SYN (`hping3`) sale como `PortScan`.** CIC-IDS2017 no tiene inundaciones SYN, así que el modelo no conoce esa clase y la asigna a la más parecida. Que avise es útil; la clase no es la correcta.
- **DNS cifrado.** Las consultas DNS cifradas (DoT y DoH) no se pueden redirigir ni leer, así que no aparecen en `dns.jsonl`. El ranking de dominios del panel es incompleto para los dispositivos que las usan.
- **Tráfico local no clasificado.** El multicast, el broadcast `255.255.255.255` y el IGMP no se clasifican. Un ataque que usara solo ese tráfico no se vería.
- **Solo equipos propios.** Los ataques de esta guía solo van contra `192.168.50.1`, el PC, y el escaneo 6.5 contra tu propio móvil. No los cambies por direcciones de terceros ni de Internet.
- **Ataques parciales.** `hping3` y `slowhttptest` no reproducen los ataques exactos del dataset. Sirven para comprobar el comportamiento, no para medir una tasa de acierto oficial.

## Tabla de resultados

Rellena una fila por ataque. Copia la tabla en `artifacts/live_results.md` (el mismo fichero del paso 9).

| Ataque | Comando | Clase esperada | Alertas agregadas (clase y nº) | Alertas por flujo (clase y nº) | Notas |
|---|---|---|---|---|---|
| Escaneo de puertos | `nmap -sS -p 1-1000 192.168.50.1` | 1 PortScan | | | |
| Denegación lenta | `slowhttptest -c 500 -H -i 10 -r 100 -l 120 -u http://192.168.50.1:8080/` | Detectado como ataque; la clase puede salir FuerzaBruta o DoS | | | |
| Fuerza bruta SSH | `hydra -l nidstest -P /tmp/wordlist-lab.txt -s 2222 -t 4 ssh://192.168.50.1` | 1 FuerzaBruta | | | |
| Inundación SYN | `hping3 -S -p 8080 -i u1000 -c 20000 192.168.50.1` | (informativo; sale como PortScan) | | | |
| Escaneo al móvil | `nmap -sS -p 1-1000 IP_MOVIL` | 1 PortScan | | | IP del móvil: |
| Falsas alarmas en vivo | móvil navegando y viendo vídeo 15 min | 0 alertas agregadas | | | umbral, `--agg-min-flows` y `--agg-class`: |
| Falsas alarmas reproducibles | `movil.pcap` | 0 alertas agregadas | | | modelo usado: |

### Resultados de calibración

Medidos con datos reales antes de la validación en vivo. Con ellos se eligió el modelo recomendado (`best_cap_lat.pt`, desde la Fase 1c; antes `best_cap.pt`) y los umbrales de agregación por defecto (20 flujos en 60 segundos; `FuerzaBruta`, 10 flujos en 120 segundos contra el mismo equipo).

Qué significan las medidas. El *recall* de una clase es la parte de sus flujos reales que el modelo detecta. La *precisión* es la parte de los flujos que el modelo pone en esa clase que de verdad lo son. La *macro-F1* combina las dos y hace la media entre las cinco clases, de modo que todas pesan igual. La *confianza* es la probabilidad que el modelo da a su respuesta (de 0 a 1).

#### Por qué no se detectaba el escaneo al móvil (Fase 1c)

Un escaneo `nmap` contra el móvil no daba ninguna alerta. La causa es el tiempo de respuesta. El móvil, por Wi-Fi, contesta a cada intento de conexión con 100 a 240 milisegundos de retraso. En CIC-IDS2017 las víctimas estaban conectadas por cable y contestaban en unos 0 ms, así que todos los flujos de escaneo del dataset duran 0 ms. El modelo aprendió una regla demasiado estrecha: "escaneo = flujo instantáneo". Un flujo de escaneo que tarda 200 ms no encajaba en esa regla y lo daba por normal.

El arreglo es `--augment-latency`: al entrenar, se suma a los flujos un retraso simulado al azar (entre 0,1 y 300 ms), para que el modelo vea escaneos, ataques y tráfico normal con retrasos de todo tipo y deje de usar el retraso como pista. Esta técnica se llama *aleatorización de dominio* (*domain randomization*): variar al azar en el entrenamiento lo que cambia entre el entorno del dataset y el real, para que el modelo no dependa de ello.

Prueba con un escaneo sintético (generado por programa) de 1.000 puertos, con la víctima contestando con distintos retrasos:

| Retraso de la víctima | `best_cap.pt` (anterior) | `best_cap_lat.pt` (nuevo) |
|---|---|---|
| 0,03 ms | 1.000 / 1.000 `PortScan` | 1.000 / 1.000 `PortScan` |
| 1 ms | 1.000 / 1.000 `PortScan` | 1.000 / 1.000 `PortScan` |
| 5 ms | no detectado con confianza alta (1.000 `PortScan`, todos con confianza < 0,8; aparecen en `alerts.lowconf.jsonl`) | 1.000 / 1.000 `PortScan` |
| 20 ms | 0 (los 1.000 como `Benigno`) | 1.000 / 1.000 `PortScan` |
| 50 ms | 0 (los 1.000 como `Benigno`) | 1.000 / 1.000 `PortScan` |
| 100 ms | 0 (los 1.000 como `Benigno`) | 1.000 / 1.000 `PortScan` |
| 240 ms | 0 (los 1.000 como `Benigno`) | 1.000 / 1.000 `PortScan` |

El modelo anterior solo detecta el escaneo con confianza alta hasta 1 ms de retraso; a 5 ms ya lo ve como `PortScan`, pero con confianza baja, así que no genera alertas normales; desde 20 ms lo clasifica todo como `Benigno`. El nuevo detecta los 1.000 flujos con todos los retrasos, siempre con confianza de 0,8 o más.

#### Modelo recomendado: `best_cap_lat.pt`

- **Test de CIC-IDS2017.** Macro-F1: 0,985 (el anterior, `best_cap.pt`: 0,988). En el test sin super-paquetes (el más parecido al tráfico en vivo): 0,856 (antes 0,840). Recall por clase en ese test: Benigno 0,994, PortScan 0,998, DoS 0,901, DDoS 0,932, FuerzaBruta 0,985. La pequeña bajada en el test completo probablemente es el precio de no depender del retraso; en el test más parecido al vivo, mejora.
- **Captura del móvil** (`movil.pcap`, 23 minutos): 0 alertas agregadas. Con el modelo anterior también eran 0 (61 flujos marcados como ataque de 1.745, todos descartados por la agregación).
- **Grabación del laboratorio** (`lab-ataques.pcap`, ataques propios desde `atk` contra el PC): el escaneo `nmap` da 1 alerta `PortScan`, `hydra` da 1 alerta `FuerzaBruta` y `slowhttptest` da 1 alerta `DoS` (en vivo la clase puede salir `FuerzaBruta`, ver "Limitaciones"). Las tres señalan como atacante a `192.168.50.200`. Antes de la Fase 1c, la alerta de `slowhttptest` salía con el PC (`192.168.50.1`) como origen, y `hydra` no llegaba al umbral de 20 flujos en 60 s (produce unos 13 flujos de fuerza bruta por minuto); por eso `FuerzaBruta` tiene ahora su propio umbral.
- **Validación en vivo (cierre de la Fase 1).** Con `best_cap_lat.pt` en la red del laboratorio:
  - Escaneo `nmap` contra el PC: detectado (alerta agregada `PortScan` desde `192.168.50.200`).
  - Escaneo `nmap` contra el móvil: detectado (alerta agregada `PortScan` desde `192.168.50.200`).
  - Fuerza bruta `hydra` contra SSH: detectada (alerta agregada `FuerzaBruta` contra `192.168.50.1`, puerto 2222).
  - Denegación lenta `slowhttptest`: detectada como ataque unos 10 segundos después de empezar, con el atacante y el objetivo correctos, pero con la clase `FuerzaBruta` en lugar de `DoS` (ver "Limitaciones").
  - Móvil navegando: 0 falsas alarmas (alertas agregadas).
- **Test de CIC-IDS2017 por herramienta (medido con `best_cap.pt`; no repetido con `best_cap_lat.pt`):** todas las herramientas de ataque (PortScan, DoS Hulk, GoldenEye, slowloris, Slowhttptest, DDoS LOIT, FTP-Patator y SSH-Patator) generan alertas agregadas con 20 flujos.

La macro-F1 baja en el test sin super-paquetes sobre todo por la precisión. En ese subconjunto quedan pocos flujos de ataque, así que unos pocos flujos benignos mal clasificados pesan mucho frente a ellos y la precisión de las clases de ataque cae. El recall sigue alto: el modelo sigue encontrando casi todos los ataques.

#### Cambio de modelo en la fase rigor (2026-12-11)

- **Qué es.** El nuevo `artifacts/best_cap_lat.pt` es un `residual_mlp` entrenado con tope de paquetes y aumento de latencia (`cap_lat`), **semilla 1**. Se eligió por la validación, sin mirar el test: es la mejor en macro-F1 sin super-paquetes (0,8635; la semilla 2 empata con 0,8633 y la semilla 0 queda en 0,8557). La arquitectura y las cifras de la Fase 1 de arriba no cambian: es el mismo modelo con otra semilla.
- **Escaneo sintético de 1.000 puertos** pasado por `nids.live` completo, con RTT de 0,03 a 240 ms:

| Modelo | Resultado en todos los retrasos (0,03 a 240 ms) |
|---|---|
| Anterior (fase 1) | 1.000 / 1.000 `PortScan` y 1 alerta agregada |
| Nuevo, semilla 1 | 1.000 / 1.000 `PortScan` y 1 alerta agregada |
| Semilla 2 (comparación) | 1.000 / 1.000 `PortScan` y 1 alerta agregada |
| Control `best_cap.pt` (sin aumento de latencia) | 0 desde 20 ms (como en la tabla de arriba) |

- **El anterior** queda como `artifacts/best_cap_lat_fase1.pt` (con su informe `best_cap_lat_fase1.json`). Para volver a él, copiarlo sobre `best_cap_lat.pt`.
- **Compatibilidad.** El artefacto se guarda sin las opciones `residual` y `batchnorm` cuando valen lo de por defecto, así que carga con el código de `main` y con el de la rama (mismos pesos, diferencia de probabilidades 0,0).
- **Pendiente de repetir con el modelo nuevo** (solo en el PC del laboratorio):
  1. `movil.pcap`, falsas alarmas:
     ```bash
     uv run python -m nids.live --source ~/movil.pcap --model artifacts/best_cap_lat.pt --alerts /tmp/movil-alerts.jsonl
     ```
     Esperado: 0 alertas agregadas (`alerts.jsonl` vacío).
  2. `lab-ataques.pcap`, ataques propios:
     ```bash
     uv run python -m nids.live --source ~/lab-ataques.pcap --model artifacts/best_cap_lat.pt --alerts /tmp/lab-alerts.jsonl
     ```
     Esperado: 1 alerta `PortScan` (nmap), 1 `FuerzaBruta` (hydra) y 1 `DoS` o `FuerzaBruta` (slowhttptest), las tres con atacante `192.168.50.200`.
  3. Prueba en vivo (la ejecuta el usuario con `sudo`; ataques solo desde `atk`):
     ```bash
     sudo .venv/bin/python -m nids.live --source br-nids --model artifacts/best_cap_lat.pt --alerts alerts.jsonl
     ```
     Esperado: `nmap` contra el PC y contra el móvil dan alerta `PortScan`, `hydra` da `FuerzaBruta` y `slowhttptest` se detecta como ataque (la clase puede salir `FuerzaBruta`); con el móvil navegando, 0 falsas alarmas.
