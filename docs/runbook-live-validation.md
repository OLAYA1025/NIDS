# Validación en vivo del NIDS

Esta guía explica cómo comprobar que el detector avisa cuando hay ataques y cuántas falsas alarmas da con tráfico normal. Los pasos los ejecutas tú. Los agentes no ejecutan la red ni los ataques.

## Qué vas a probar

El PC hace de punto de acceso Wi-Fi y de router. Un programa (`nids.live`) mira el tráfico que pasa por la LAN del laboratorio, `br-nids`, y clasifica cada conexión como normal o como ataque. Las alertas se escriben en `alerts.jsonl`.

Como no tienes un segundo ordenador, el "atacante" es una **zona de red aislada** dentro de tu propio PC. Linux la llama *network namespace* (en esta guía, `atk`). Desde `atk` lanzas herramientas de prueba contra el propio PC, en la IP `192.168.50.1`. Solo atacas tu equipo. Nunca atacas equipos de terceros ni de Internet.

Términos que vas a leer:

- **Flujo**: una conversación entre dos equipos (quién habló con quién, cuántos paquetes y bytes, cuánto duró). El detector no mira paquetes sueltos, mira flujos.
- **Modelo** (`artifacts/best.pt`): el fichero con lo que la red neuronal aprendió del dataset. Es una *red neuronal* (un programa de aprendizaje profundo, *deep learning*) entrenada en CPU.
- **Confianza**: un número entre 0 y 1 que dice cuánta seguridad tiene el modelo en su respuesta. El umbral por defecto es 0,8.
- **Idle timeout**: si una conexión lleva 15 segundos sin actividad, se da por cerrada y se evalúa. Por eso las alertas aparecen con retraso. Espera siempre al menos 30 segundos tras cada ataque antes de mirar las alertas.

## Requisitos previos

### 1. Modelo entrenado

Necesitas el fichero `artifacts/best.pt`. Se crea entrenando con el dataset CIC-IDS2017, que se prepara siguiendo [docs/dataset-howto.md](dataset-howto.md). Con los datos ya procesados, el entrenamiento es:

```bash
uv run python -m nids.train --days monday tuesday wednesday friday
```

Si se queda sin memoria (el PC va muy lento o el proceso muere con `Killed`), repite añadiendo `--max-rows-per-class 300000`, que limita a 300 000 los flujos de cada clase usados para entrenar. Más detalles en el apartado "Entrenar" de [docs/dataset-howto.md](dataset-howto.md).

Comprueba que existe:

```bash
ls -lh artifacts/best.pt
```

Resultado esperado: una línea con el fichero y su tamaño. Si dice `No such file`, no sigas: falta entrenar.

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

`jq` sirve para leer las alertas; si no lo quieres instalar, usa `grep` (ver el paso 7). `ethtool` lo usan los scripts de red para desactivar los offloads (ver el requisito 4); si falta, los scripts avisan y siguen.

### 3. Docker y el reenvío de paquetes

Docker, al arrancar, pone la cadena `FORWARD` de iptables en política `DROP`: bloquea el reenvío de paquetes entre interfaces. Eso afecta a los clientes Wi-Fi que quieran salir a Internet a través del PC. Los ataques de los pasos 5 a 7 **no se ven afectados**, porque van contra el propio PC y no atraviesan el router. Pero el **paso 8** (navegar desde el móvil para medir falsas alarmas) y el criterio de éxito de la Fase 1 "un dispositivo se conecta y navega" **dependen de esto**: sin la solución de abajo, el móvil se conecta a `NIDS-LAB` pero no navega.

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

Alternativa, solo si no usas Docker para nada más: deshabilitarlo (`sudo systemctl disable --now docker.service docker.socket`) y **reiniciar** el PC. Tras el reinicio, como Docker no arranca, nadie pone la política `DROP`. Para volver a usarlo: `sudo systemctl enable --now docker.service docker.socket`. Afecta a todos tus contenedores.

Tú decides qué opción usar. Los agentes nunca ejecutan ninguno de estos comandos.

### 4. Offloads de la tarjeta de red

Las tarjetas de red pueden juntar varios paquetes en uno grande al recibir, o dejar que la tarjeta trocee los grandes al enviar (*offloads*: GRO, LRO, GSO, TSO). Con eso activo, el detector vería "paquetes" de hasta 64 KB, mucho más grandes que los del dataset de entrenamiento, donde ningún paquete supera unos 1500 bytes. Las features de tamaño de paquete no se parecerían a las aprendidas.

Por eso `net-up.sh` desactiva esos offloads en la WAN, en el AP y en `br-nids` (con `ethtool`), y `attacker-ns.sh up` hace lo mismo en el cable virtual del atacante. `net-down.sh` deja la WAN y el AP como estaban: el estado previo se guarda en `/run/nids/offloads`. Si tu tarjeta no permite cambiar alguno, el script avisa y sigue. Con los offloads desactivados la red puede ir un poco más lenta, sin otro efecto.

## Pasos

Sigue el orden. Cada paso dice qué deberías ver. Necesitas tres terminales: **A** para el detector, **B** para los servicios de prueba y **C** para los ataques. Todos los comandos se escriben desde la carpeta del proyecto.

### Paso 1. Levantar la red del laboratorio

Terminal C:

```bash
sudo scripts/net-up.sh --pass 'CLAVE_DEL_WIFI_DEL_LAB'
```

Cambia `CLAVE_DEL_WIFI_DEL_LAB` por una contraseña propia de 8 a 63 caracteres. Resultado esperado: al final aparece `Listo: AP 'NIDS-LAB' en wlp0s20f3, LAN 192.168.50.1/24 en br-nids, salida por enp0s20f0u1u2c2.`

Antes verás líneas `+ ethtool -K ... off`, que desactivan los offloads (requisito 4). Algún `AVISO: no se pudo desactivar el offload ...` es normal si la tarjeta no admite ese cambio.

Aviso: mientras el AP esté activo, el PC **deja de conectarse a tu Wi-Fi habitual**. Sigue saliendo a Internet por el cable (WAN).

### Paso 2. Crear el atacante

Terminal C:

```bash
sudo scripts/attacker-ns.sh up
```

Resultado esperado: `Listo: namespace atk con 192.168.50.200/24 en br-nids, puerta de enlace 192.168.50.1.`

Comprobación:

```bash
sudo ip netns exec atk ping -c 2 192.168.50.1
```

Resultado esperado: dos respuestas (`2 received`). Si falla, para y revisa el paso 1.

### Paso 3. Arrancar el detector

Antes de arrancar, aparta las alertas de pruebas anteriores. El detector añade líneas al final de `alerts.jsonl` y no borra nada, así que sin este paso los conteos mezclarían sesiones. Si el fichero no existe, el comando dirá `No such file` y no pasa nada:

```bash
mv alerts.jsonl alerts.anterior.jsonl
mv alerts.lowconf.jsonl alerts.lowconf.anterior.jsonl
```

Terminal A. La captura de paquetes necesita permisos de administrador, por eso usa `sudo`:

```bash
sudo .venv/bin/python -m nids.live --source br-nids --model artifacts/best.pt --alerts alerts.jsonl
```

Resultado esperado: el programa se queda esperando sin salir y muestra mensajes de arranque. Cada alerta aparece también en esta terminal, con una línea que empieza por `[ALERTA]`. No cierres esta terminal hasta el paso 9. Las alertas van a `alerts.jsonl` y las sospechas de confianza baja a `alerts.lowconf.jsonl`.

### Paso 4. Arrancar los servicios de prueba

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

Resultado esperado: `200`.

Crea también la lista de contraseñas de prueba para el ataque de fuerza bruta. Es un fichero de 200 líneas (`pass1`, `pass2`, ..., `pass200`) en `/tmp`, que se borra solo al reiniciar. Hacen falta bastantes intentos para que el ataque se parezca a los del dataset:

```bash
seq -f 'pass%g' 1 200 > /tmp/wordlist-lab.txt
```

### Paso 5. Lanzar los ataques

Todos se lanzan desde el namespace `atk` (terminal C), así el tráfico sale del atacante y entra por el bridge. Haz **un ataque cada vez** y espera al paso 6 entre uno y otro.

**5.1. Escaneo de puertos (PortScan).** Revisa los puertos 1 a 1000 del PC con un escaneo SYN:

```bash
sudo ip netns exec atk nmap -sS -p 1-1000 192.168.50.1
```

Resultado esperado: una lista de puertos, la mayoría `closed`, y el aviso de que el escaneo ha terminado. Dura unos segundos.

**5.2. Denegación de servicio lenta (DoS).** Abre 500 conexiones HTTP y las mantiene abiertas enviando cabeceras muy despacio, lo que agota el servidor web. Dura unos 2 minutos:

```bash
sudo ip netns exec atk slowhttptest -c 500 -H -i 10 -r 100 -l 120 -u http://192.168.50.1:8080/
```

Resultado esperado: un informe al final con el estado de las conexiones. El servidor puede seguir respondiendo, y eso no es un fallo de la prueba.

**5.3. Fuerza bruta contra SSH (FuerzaBruta).** Prueba las contraseñas de la lista contra el usuario `nidstest`, que **no existe**. Por eso todos los intentos fallan, que es lo que queremos:

```bash
sudo ip netns exec atk hydra -l nidstest -P /tmp/wordlist-lab.txt -s 2222 -t 4 ssh://192.168.50.1
```

Resultado esperado: al final, un mensaje con `0 valid password` (ninguna contraseña válida encontrada).

**5.4. Inundación ligera de paquetes SYN (segunda prueba de DoS).** Envía 20.000 paquetes SYN al puerto 8080 a un ritmo controlado (uno cada milisegundo, unos 20 segundos). **No uses `--flood`**: satura el PC sin límite.

```bash
sudo ip netns exec atk hping3 -S -p 8080 -i u1000 -c 20000 192.168.50.1
```

Resultado esperado: un resumen con los paquetes enviados. Nota: el dataset CIC-IDS2017 no incluye una inundación SYN etiquetada como tal. Por eso este tráfico puede salir como `PortScan`, `DDoS` o no salir como ataque. Es una prueba de contraste, no un criterio de éxito.

### Paso 6. Esperar antes de mirar

Espera **al menos 30 segundos** después de cada ataque. El detector evalúa una conexión cuando lleva 15 segundos sin actividad. Si miras antes, verás menos alertas de las reales.

### Paso 7. Leer las alertas

Terminal C, resumen por clase:

```bash
jq -r '.label' alerts.jsonl | sort | uniq -c
```

Resultado esperado: una línea por clase con su número de alertas, por ejemplo `  412 PortScan`. Si no tienes `jq`, usa:

```bash
grep -o '"label": "[A-Za-z]*"' alerts.jsonl | sort | uniq -c
```

Para ver las alertas de un ataque concreto:

```bash
jq -c 'select(.label=="PortScan")' alerts.jsonl | head -5
```

Cada alerta tiene esta forma (el ejemplo no es un dato real):

```json
{"ts": "2026-07-07T15:40:02.114Z", "src_ip": "192.168.50.200", "src_port": 51234, "dst_ip": "192.168.50.1", "dst_port": 80, "protocol": 6, "label": "PortScan", "confidence": 0.9731}
```

Lectura: `src_ip` es el atacante (`192.168.50.200`), `dst_ip` el PC atacado y `label` la clase detectada.

**Sospechosos de confianza baja.** Si el modelo cree que un flujo es un ataque, pero con una confianza menor que el umbral (0,8 por defecto), la alerta no va a `alerts.jsonl`. Va a `alerts.lowconf.jsonl`, con el mismo formato. Mírala para entender qué duda tiene el modelo:

```bash
jq -r '.label' alerts.lowconf.jsonl | sort | uniq -c
```

Si un ataque aparece solo aquí, el modelo lo ve sospechoso pero no lo confirma. Anótalo en la tabla de resultados.

**Resultados esperados:**

| Ataque | Comando | Clase esperada | Dónde mirar |
|---|---|---|---|
| Escaneo de puertos | 5.1 `nmap -sS` | `PortScan` | `alerts.jsonl` |
| Denegación lenta | 5.2 `slowhttptest` | `DoS` | `alerts.jsonl` |
| Fuerza bruta SSH | 5.3 `hydra` | `FuerzaBruta` | `alerts.jsonl` |
| Inundación SYN | 5.4 `hping3` | `PortScan`, `DDoS` o nada | `alerts.jsonl` y `alerts.lowconf.jsonl` |

El criterio de éxito de la práctica es que el escaneo salga como `PortScan` y la denegación lenta como `DoS`. Si alguna clase no aparece, no la des por buena. Anota qué se detectó y qué no en la tabla de resultados (ver al final).

### Paso 8. Falsas alarmas con tráfico normal

Una **falsa alarma** es una alerta de ataque cuando el tráfico era normal. Para medirlas:

1. Conecta el móvil a la Wi-Fi `NIDS-LAB` con la contraseña del paso 1.
2. Anota cuántas líneas tiene el fichero: `wc -l alerts.jsonl`. Ese número es el punto de partida.
3. Durante **15 minutos** navega por varias webs y reproduce un vídeo.
4. Espera 30 segundos y vuelve a contar: `wc -l alerts.jsonl`.
5. La diferencia son las falsas alarmas de ese rato. Mira también sus clases con el paso 7.

Si el móvil se conecta pero no sale a Internet, revisa el requisito 3 (Docker).

Si hay muchas falsas alarmas, sube el umbral para que el detector solo avise con más seguridad. Para la práctica siguiente, para el detector (`Ctrl+C` en la terminal A) y arráncalo con un umbral mayor, por ejemplo 0,9:

```bash
sudo .venv/bin/python -m nids.live --source br-nids --model artifacts/best.pt --alerts alerts.jsonl --threshold 0.9
```

Subir el umbral reduce las falsas alarmas, pero también puede ocultar ataques reales. Anota el umbral que usaste.

Registra los resultados en `artifacts/live_results.md` (créalo si no existe). Añade un apartado con la fecha, la duración, el número de alertas antes y después, las clases y el umbral usado. No los escribas en `artifacts/report_comparison.md`: cada entrenamiento sobrescribe ese fichero y se perderían.

### Paso 9. Apagar todo

Haz los pasos en este orden:

1. Terminal A: detén el detector con `Ctrl+C`. Al salir imprime una línea JSON con los contadores: `flows` (flujos analizados), `alerts`, `lowconf` y `dropped`.
2. Terminal B y B2: detén el servidor web y el SSH con `Ctrl+C`.
3. Terminal C: elimina el atacante y la red:

```bash
sudo scripts/attacker-ns.sh down
sudo scripts/net-down.sh
```

Resultado esperado: `Namespace de atacante eliminado.` y `Red NIDS desmontada.`. Si añadiste las reglas de Docker, quítalas con los comandos `-D` del requisito 3.

Tras `net-down.sh` el PC vuelve a conectarse a tu Wi-Fi habitual. Si no vuelve, espera un momento o reconéctate desde el gestor de redes.

## Limitaciones

- **Tráfico entre clientes Wi-Fi.** Si dos móviles hablan entre sí dentro del AP, la radio puede reenviar ese tráfico sin pasar por el PC. El detector no lo ve de forma garantizada. Sí ve todo lo que pasa por el PC: Internet, el propio PC como destino y el NAT.
- **Cambio de entorno.** El modelo se entrenó con CIC-IDS2017, grabado en otra red de laboratorio y con otro hardware. Aquí el tráfico llega por un bridge local, con tiempos distintos (por ejemplo, el retraso entre paquetes). Por eso el modelo puede acertar menos que en las pruebas con el dataset. Un resultado malo aquí no prueba que el modelo esté mal entrenado, y uno bueno no garantiza nada frente a ataques reales.
- **Solo equipos propios.** Los ataques de esta guía solo van contra `192.168.50.1`, el PC. No los cambies por direcciones de terceros ni de Internet.
- **Ataques parciales.** `hping3` y `slowhttptest` no reproducen los ataques exactos del dataset. Sirven para comprobar el comportamiento, no para medir una tasa de acierto oficial.

## Tabla de resultados

Rellena una fila por ataque. Copia la tabla en `artifacts/live_results.md` (el mismo fichero del paso 8).

| Ataque | Comando | Clase esperada | Clase observada | Nº de alertas | Notas |
|---|---|---|---|---|---|
| Escaneo de puertos | `nmap -sS -p 1-1000 192.168.50.1` | PortScan | | | |
| Denegación lenta | `slowhttptest -c 500 -H -i 10 -r 100 -l 120 -u http://192.168.50.1:8080/` | DoS | | | |
| Fuerza bruta SSH | `hydra -l nidstest -P /tmp/wordlist-lab.txt -s 2222 -t 4 ssh://192.168.50.1` | FuerzaBruta | | | |
| Inundación SYN | `hping3 -S -p 8080 -i u1000 -c 20000 192.168.50.1` | (ninguna fija) | | | |
| Falsas alarmas | móvil navegando y viendo vídeo 15 min | Benigno | | | umbral usado: |
