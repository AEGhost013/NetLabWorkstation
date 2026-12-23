# Plugins de integración

Un plugin es un directorio con un manifiesto `plugin.json` y un ejecutable de
entrada. El backend lo lanza como proceso hijo (sin shell) con el contexto de
un laboratorio, captura su salida y expone la ejecución como un «job»
consultable desde la API y la vista Plugins.

## Descubrimiento

Directorios buscados, en orden:

1. `NETLAB_PLUGINS_DIR` (rutas separadas por `:`). Si está definida,
   **sustituye** a los demás.
2. `<home>/plugins`.
3. `plugins/` del directorio de trabajo del backend (en desarrollo, el repo).

En cada directorio se consideran subdirectorios con un `plugin.json`. Si dos
plugins comparten `id`, gana el primero encontrado. La lista se recalcula en
cada consulta: no hace falta reiniciar para plugins nuevos en directorios ya
buscados.

En la instalación, `install.sh` copia los plugins a
`/home/netlab/.netlab-workstation/plugins` (modo servicio) o
`/usr/local/share/netlab-workstation/plugins` (modo binario).

## Manifiesto (`plugin.json`)

```json
{
  "id": "wireshark",
  "name": "Wireshark (captura del laboratorio)",
  "version": "0.2.0",
  "description": "Captura tráfico del netns y lo abre en Wireshark",
  "entry": "run",
  "targets": ["lab", "interface", "bridge", "vm"],
  "requires": ["python3", "tcpdump", "nsenter"],
  "actions": [
    { "id": "open", "label": "Abrir en Wireshark", "description": "…", "timeout_secs": 0 },
    { "id": "capture", "label": "Captura de prueba (5 s)", "description": "…", "timeout_secs": 25 },
    { "id": "diagnose", "label": "Diagnóstico", "description": "…", "timeout_secs": 15 }
  ]
}
```

| Campo | Obligatorio | Notas |
|---|---|---|
| `id` | Sí | Identificador del plugin (≤ 64 caracteres en la API) |
| `name` | Sí | Nombre visible |
| `version` | No | Informativo |
| `description` | No | Texto para la UI |
| `entry` | Sí | Ruta relativa dentro del plugin, ejecutable; se rechazan `..` y rutas absolutas |
| `targets` | No | Subconjunto de `lab`, `interface`, `bridge`, `vm` (por defecto `["lab"]`) |
| `requires` | No | Comandos que deben existir en `PATH` |
| `actions[]` | No | `id`, `label`, `description?`, `timeout_secs` (0 = sin límite; por defecto 30) |

Si el manifiesto es inválido o `entry` no es ejecutable, el plugin aparece como
no disponible con la lista de problemas. Si falta algún comando de `requires`,
también aparece como no disponible (`RequirementInfo { name, found }`).

## Contexto de ejecución

### `stdin` (JSON)

```json
{
  "plugin": "wireshark",
  "action": "diagnose",
  "home": "/home/netlab/.netlab-workstation",
  "target": { "kind": "lab", "name": "" },
  "lab": {
    "id": "abc123",
    "name": "Práctica",
    "dir": "/home/netlab/.netlab-workstation/labs/abc123",
    "supervisor_pid": 12345,
    "netns": "/proc/12345/ns/net"
  },
  "state": { /* LabState completo */ }
}
```

### Variables de entorno

`NETLAB_PLUGIN_ID`, `NETLAB_PLUGIN_ACTION`, `NETLAB_LAB_ID`,
`NETLAB_LAB_NAME`, `NETLAB_LAB_DIR`, `NETLAB_SUPERVISOR_PID`, `NETLAB_NETNS`,
`NETLAB_TARGET_KIND`, `NETLAB_TARGET_NAME`, `NETLAB_HOME`,
`NETLAB_PLUGIN_DIR`.

### Objetivos

`target.kind` ∈ `lab`, `interface`, `bridge`, `vm`. El backend valida que el
objetivo exista en el estado real del laboratorio (`lab` ignora `name`); la UI
solo ofrece los válidos para el lab actual y para los `targets` del plugin.

## Ciclo de vida de un job

1. `POST /api/plugins/{id}/run` con `{action, lab_id, target?}`.
2. El backend valida plugin, acción y objetivo, y lanza `entry` en su propia
   sesión/grupo de procesos (`setsid`).
3. Dos hilos lectores acumulan `stdout` y `stderr` (hasta **64 KiB por flujo**,
   con marca de truncado).
4. Un hilo worker vigila el proceso, aplica timeout y cancelación:
   SIGTERM al grupo y SIGKILL **1,5 s** después si no termina.
5. Estados: `running`, `succeeded`, `failed`, `timeout`, `cancelled`.
6. Cada lanzamiento se registra en la auditoría del lab como
   `plugin:<id>/<acción>`.

Límites:
- Máximo **60 jobs** en memoria (`MAX_JOBS`); los terminados más antiguos se
  descartan.
- Al borrar un laboratorio se cancelan sus jobs en curso.
- Al apagar el backend se cancelan todos.
- Los jobs no se persisten entre reinicios.

## Seguridad

- Los plugins se ejecutan **fuera** del netns del laboratorio, con los permisos
  del usuario del servicio. Son código local de confianza.
- Solo debe poder escribir en los directorios de plugins quien administre el
  servicio: en la instalación real `<home>/plugins` es de `netlab` y el usuario
  de escritorio no puede modificarlo. En desarrollo, cualquiera con acceso de
  escritura a `plugins/` o `NETLAB_PLUGINS_DIR` puede ejecutar código como el
  backend.
- El backend no descarga plugins de la red y valida ids, `entry`, objetivos,
  acciones y rutas.
- La ejecución exige token de sesión y CSRF como el resto de la API.
- Para inspeccionar solo tráfico del laboratorio, los plugins pueden entrar en
  el netns (como hace Wireshark con `nsenter`); para tocar el host necesitan
  los permisos del usuario del servicio, no root.

## API de plugins

| Método | Ruta | Uso |
|---|---|---|
| `GET` | `/api/plugins` | Lista plugins, requisitos, acciones y directorios buscados: `{plugins, dirs}` |
| `POST` | `/api/plugins/{id}/run` | Lanza acción: `{action, lab_id, target: {kind, name}}` → `PluginJob` |
| `GET` | `/api/plugins/jobs?lab_id={lab}` | Ejecuciones (opcionalmente filtradas) |
| `GET` | `/api/plugins/jobs/{job_id}` | Estado, salida y error de una ejecución |
| `POST` | `/api/plugins/jobs/{job_id}/cancel` | Cancela una ejecución en curso |

`PluginInfo` expone `id`, `name`, `version`, `description`, `targets`,
`requires` (con `found`), `actions`, `available` y problemas detectados.
`PluginJob` incluye id, plugin, acción, lab, objetivo, estado, tiempos,
`stdout`, `stderr`, truncado y código de salida/error.

Ejemplo:

```bash
TOKEN=$(cat ~/.netlab-workstation/session.token)
curl -s -H "x-netlab-token: $TOKEN" http://127.0.0.1:8787/api/plugins | jq .
curl -s -H "x-netlab-token: $TOKEN" -H 'Content-Type: application/json' \
  -d '{"action":"diagnose","lab_id":"<id>","target":{"kind":"lab","name":""}}' \
  http://127.0.0.1:8787/api/plugins/wireshark/run | jq .
```

## Plugin de referencia: Wireshark

`plugins/wireshark/` (`plugin.json` + `run`):

- Entra en el netns del lab con
  `nsenter -t $NETLAB_SUPERVISOR_PID -U -n --preserve-credentials -- …`,
  ejecuta `tcpdump -i <interfaz> -U -s 0 -w -` y transmite el pcap a
  `wireshark -k -i -`. Funciona sin root porque el backend corre con el mismo
  usuario que creó el user namespace del supervisor.
- Objetivos:
  - `lab`: captura en `any`;
  - `interface` y `bridge`: usan su nombre;
  - `vm`: usa el tap de la primera NIC de la VM.
- Acciones:
  - **Abrir en Wireshark** (`open`, sin timeout): requiere `wireshark` en
    `PATH` y `DISPLAY`/`WAYLAND_DISPLAY` en el entorno del backend. Cerrar
    Wireshark o pulsar Cancelar termina también `tcpdump`.
  - **Captura de prueba (5 s)** (`capture`): guarda el `.pcap` en
    `<lab_dir>/plugin-output/wireshark/captura-AAAAMMDD-HHMMSS.pcap`, muestra
    número de paquetes y primeras líneas; no requiere Wireshark ni sesión
    gráfica. `NETLAB_CAPTURE_SECS` acorta la duración (tests usan `1`).
  - **Diagnóstico** (`diagnose`): comprueba herramientas, sesión gráfica,
    acceso al netns y taps de las VMs.
- El pcap queda dentro del directorio del lab y se borra con él.
- **dumpcap no ejecutable**: si el `dumpcap` del sistema no es ejecutable por el
  usuario (habitual: `root:wireshark 0754`), el plugin crea en
  `<home>/cache/wireshark-prefix/` copias propias de `wireshark` y `dumpcap`
  con modo `0755`, sin setuid ni capabilities; la copia de `dumpcap` solo lee
  el pcap que llega por `stdin`. Así «Abrir en Wireshark» funciona sin `sudo`
  ni modificar el sistema.
- Opcionalmente se puede usar el `dumpcap` del sistema añadiendo el usuario al
  grupo `wireshark` (`sudo usermod -aG wireshark "$USER"` y reiniciar sesión).
  `install.sh` añade al grupo, si existe, a `netlab` y `SUDO_USER`.

El servicio systemd no tiene sesión gráfica por defecto; en ese caso usar
«Captura de prueba» y abrir el `.pcap` desde el host.

## Crear un plugin propio

1. Crea `plugins/<id>/plugin.json` con `entry` apuntando a un ejecutable
   relativo (p. ej. `run` con `chmod +x`).
2. Declara `targets` y `requires`.
3. Lee el contexto JSON de `stdin` y/o las variables `NETLAB_*`.
4. Prueba primero una acción con `timeout_secs` corto y el objetivo `lab`.
   Si el script falla, el job queda en `failed` con su `stderr` en la UI.
