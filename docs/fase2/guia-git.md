# Guía de git para el equipo

Esta guía es para quien tiene poca experiencia con git y va a trabajar en este repositorio (el del NIDS, el detector de intrusiones en red de la asignatura). Explica, con los comandos exactos, cómo traer el proyecto, hacer cambios en una rama propia, subirlos a GitHub y pedir que se unan a la versión principal. **git** guarda la historia de los ficheros del proyecto; **GitHub** es la web donde vive la copia compartida, en <https://github.com/OLAYA1025/NIDS>. El repositorio es **público**: todo lo que se suba lo puede ver cualquiera.

## Términos

- **Repositorio**: la carpeta del proyecto con toda su historia.
- **Commit**: una foto de los cambios, con un mensaje que dice qué se hizo.
- **Rama** (*branch*): una línea de trabajo independiente. `main` es la principal.
- **Remoto** (`origin`): la copia del repositorio en GitHub.
- **Push**: subir tus commits a GitHub. **Fetch** o **pull**: traer los de los demás.
- **Pull Request** (PR): una petición en GitHub para unir tu rama a `main`. Ahí otro compañero revisa los cambios antes de aceptarlos.
- **Conflicto**: dos personas cambiaron las mismas líneas de un fichero y git no sabe cuál dejar. Lo decides tú.

## Reglas del equipo

- `main` siempre funciona. Nadie trabaja ni hace commits directamente en `main`.
- Una rama corta por tarea, con un prefijo: `feat/` para algo nuevo, `fix/` para un arreglo, `docs/` para documentación. Ejemplos: `feat/backend-ingesta-alertas`, `feat/frontend-pagina-alertas`, `fix/backend-offset-truncado`.
- Mensajes de commit con el mismo prefijo que el resto del proyecto: `feat:`, `fix:`, `chore:` (tareas de mantenimiento, como dependencias) o `docs:`. Ejemplo: `feat: ingesta de alerts.jsonl`.
- Todo entra en `main` por un Pull Request revisado por otro compañero.
- **Quién revisa qué:**
  - Cambios en `contract/` (el formato de los ficheros entre la detección y el backend): los revisan **detección y backend**. Ver [contrato.md](contrato.md), "Versionado".
  - Cambios en la API (endpoints, campos de las respuestas): los revisan **backend y frontend**.
  - El resto: cualquier otro compañero.

## Una vez: preparar git y traer el proyecto

Dile a git tu nombre y tu correo (los que usas en GitHub):

```bash
git config --global user.name "Tu Nombre"
git config --global user.email "tu@correo.com"
```

Clona el repositorio (crea la carpeta `NIDS` con todo dentro) y entra en ella:

```bash
git clone https://github.com/OLAYA1025/NIDS.git
cd NIDS
```

Para poder subir cambios, GitHub te pedirá identificarte. Lo más sencillo es instalar la herramienta de GitHub (`gh`) y ejecutar `gh auth login` una vez, o configurar una clave SSH siguiendo la ayuda de GitHub. Antes, el dueño del repositorio tiene que añadirte como colaborador (ver el final de esta guía).

## Cada tarea: del cambio al Pull Request

### 1. Partir de un `main` actualizado

```bash
git switch main
git pull
```

### 2. Crear tu rama

```bash
git switch -c feat/backend-ingesta-alertas
```

`-c` crea la rama y te cambia a ella. Comprueba en qué rama estás con `git status` (primera línea: `On branch ...`).

### 3. Trabajar y hacer commits

Mira qué ficheros has cambiado:

```bash
git status
```

Añade los que quieres incluir, uno a uno o por carpeta, y haz el commit:

```bash
git add backend/src/ingest.rs backend/migrations/
git commit -m "feat: ingesta de alerts.jsonl"
```

Mejor `git add` con rutas concretas que `git add .`: así no se cuela un fichero que no querías (ver "Qué no subir nunca"). Haz commits pequeños, cada uno con un cambio que se entiende solo.

### 4. Subir la rama a GitHub

La primera vez:

```bash
git push -u origin feat/backend-ingesta-alertas
```

`-u` recuerda la relación entre tu rama y la de GitHub. Las siguientes veces basta con `git push`.

### 5. Abrir el Pull Request

1. Entra en <https://github.com/OLAYA1025/NIDS>. Arriba aparece un aviso con tu rama y el botón **Compare & pull request**. Si no aparece, ve a la pestaña **Pull requests** → **New pull request**, elige `base: main` y `compare:` tu rama.
2. Título: como un mensaje de commit (`feat: ingesta de alerts.jsonl`).
3. Descripción: qué hace, cómo probarlo (los comandos) y qué queda pendiente.
4. A la derecha, en **Reviewers**, elige al compañero que debe revisarlo (ver "Quién revisa qué").
5. Pulsa **Create pull request**.

Con `gh` instalado, lo mismo desde la terminal: `gh pr create --base main --fill`.

### 6. Revisar y corregir

- **Si te piden cambios**: hazlos en la misma rama, commit y `git push`. El Pull Request se actualiza solo.
- **Si te toca revisar**: en el Pull Request, pestaña **Files changed**, deja comentarios en las líneas que haga falta y, al terminar, **Review changes** → **Approve** (aprobar) o **Request changes** (pedir cambios). Mira sobre todo que el cambio haga lo que dice, que tenga tests y que no suba datos ni secretos.
- Cuando está aprobado, quien lo abrió pulsa **Merge pull request**. Después puedes borrar la rama con el botón **Delete branch**.

Tras el merge, vuelve a `main` y bórrala también en tu PC:

```bash
git switch main
git pull
git branch -d feat/backend-ingesta-alertas
```

## Actualizar tu rama con lo nuevo de `main`

Si mientras trabajabas otros han unido cambios a `main`, trae esos cambios a tu rama. Primero guarda tu trabajo con un commit (git no deja hacer esto con cambios a medias). Luego:

```bash
git fetch origin
git rebase origin/main
```

`rebase` coloca tus commits encima de la versión nueva de `main`, como si hubieras empezado ahora. Después hay que subir la rama con `--force-with-lease`, porque su historia ha cambiado:

```bash
git push --force-with-lease
```

`--force-with-lease` solo sobrescribe tu rama de GitHub si nadie más ha subido nada a ella. Úsalo **solo en tu propia rama, nunca en `main`**.

Alternativa más sencilla, si prefieres no reescribir la historia:

```bash
git fetch origin
git merge origin/main
git push
```

`merge` crea un commit que junta las dos historias. No hace falta forzar nada.

## Resolver un conflicto

Si `rebase` o `merge` se para con `CONFLICT (content): Merge conflict in <fichero>`:

1. `git status` lista los ficheros en conflicto (`both modified`).
2. Abre cada uno. Verás bloques así:

   ```
   <<<<<<< HEAD
   lo que hay en una versión
   =======
   lo que hay en la otra
   >>>>>>> ...
   ```

3. Deja el texto como debe quedar (una de las dos versiones o una mezcla) y **borra las tres líneas de marcas** (`<<<<<<<`, `=======` y `>>>>>>>`). VS Code y otros editores tienen botones para elegir.
4. Marca el fichero como resuelto: `git add <fichero>`.
5. Continúa:
   - si estabas en un `rebase`: `git rebase --continue` (puede parar otra vez en el siguiente commit; repite);
   - si estabas en un `merge`: `git commit`.
6. Pasa los tests antes de subir.

Si te lías, puedes volver al punto de partida con `git rebase --abort` o `git merge --abort`. Si no sabes qué versión es la buena, pregunta a quien hizo el otro cambio.

## Qué no subir nunca

El repositorio es público. Nunca subas:

- **`.env`**: tiene tus contraseñas y rutas locales. Ya está en `.gitignore`. Para compartir una variable nueva, añádela a `.env.example` con un valor de ejemplo.
- **`data/`**: ni los datos reales del laboratorio (`data/live/`, con la navegación de quien se conecte a la red) ni los de prueba (`data/sample/`), ni el dataset (`data/raw/`, `data/processed/`).
- **Grabaciones de tráfico** (`*.pcap`, `*.pcapng`) y sesiones de prueba (`sesiones/`, `alerts*.jsonl` fuera de `contract/v1/examples/`).
- **Modelos entrenados** (`artifacts/`) y bases descargadas (geolocalización, fabricantes).
- Contraseñas, claves o tokens dentro del código.

`.gitignore` ya cubre casi todo esto. Antes de cada commit, revisa `git status` y la lista de ficheros de `git diff --staged --stat`. Si añadiste algo por error **antes** del commit, quítalo con `git restore --staged <fichero>`. Si ya lo subiste a GitHub, avisa enseguida al dueño del repositorio: borrarlo en un commit nuevo no lo quita de la historia, y una contraseña subida hay que cambiarla.

## Para el dueño del repositorio (en GitHub)

Estos pasos los hace el usuario, que es el dueño de `OLAYA1025/NIDS`.

**Añadir a los compañeros como colaboradores:**

1. En el repositorio, **Settings** → **Collaborators** (en el menú de la izquierda, dentro de "Access").
2. **Add people**, escribe el usuario de GitHub de cada compañero y confirma.
3. Cada compañero recibe una invitación por correo y tiene que aceptarla.

**Proteger `main`** (que nadie pueda subir directamente y todo pase por un Pull Request aprobado):

1. **Settings** → **Branches** → **Add branch protection rule** (o, en la interfaz nueva, **Rules** → **Rulesets** → **New branch ruleset**, con destino la rama `main`).
2. En el patrón de rama, escribe `main`.
3. Activa **Require a pull request before merging** y, dentro, **Require approvals** con **1** aprobación.
4. Activa también **Do not allow bypassing the above settings** (en los rulesets, deja vacía la lista de **Bypass list**). Sin esto, tú como dueño o administrador podrías seguir subiendo directamente a `main`.
5. Guarda con **Create** o **Save changes**.

Desde ese momento, un `git push` directo a `main` falla y los cambios solo entran por Pull Request con una aprobación. El nombre exacto de las opciones puede cambiar un poco según la versión de GitHub.
