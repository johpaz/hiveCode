# hivecode

**Agente de código para tu terminal. Un solo binario en Rust, multi‑proveedor.**

`hivecode` recibe una tarea y la resuelve con un agente, **BEE**, que lee, edita y comprueba por sí mismo
y lo hace todo en un solo hilo (sin enjambre ni sub‑agentes), construido sobre el motor del SDK de Hive Agents
(`hive-agent-core`). Cada tarea trabaja en su propia copia de git (`git worktree`), el agente comprueba su cambio con las pruebas del proyecto y se integra al terminar; todo
cambio integrado se puede deshacer con `hivecode rollback`.

> **Sin Bun ni Node.** Un único ejecutable con la TUI incrustada. En Linux enlaza `libdbus-1` y
> `libsystemd` del sistema (llavero de claves); suele venir instalada en cualquier escritorio. Base de datos: HiveDB (la misma
> que usan las sesiones del SDK). Licencia: ver [`LICENSE`](./LICENSE).

## Compilar

Requiere la cadena fijada en `rust-toolchain.toml` y `git`. El motor del SDK de Hive Agents
(`hive-agent-core`) se descarga solo, como dependencia de Cargo, desde su
[release publicado](https://github.com/johpaz/hiveSDK-Rust/releases) (la etiqueta está fijada en
`Cargo.toml`). En Linux hacen falta `libdbus-1-dev` y `pkg-config` (el SDK usa el llavero del sistema).

```bash
scripts/build-rust.sh          # dist/hivecode-rust-<os>-<arch> (+ .sha256), con la TUI incrustada
```

## Primeros pasos

```bash
hivecode onboard                       # elige proveedor y guarda su clave
hivecode doctor                        # comprueba proveedor, clave, base de datos, TUI, git
hivecode                               # la TUI
hivecode run "explica este proyecto"   # una tarea suelta
hivecode run --mode auto "añade validación al formulario de alta y sus pruebas"
```

Si vienes de la versión anterior (TypeScript) y existe `~/.hivecode/data/hivedb`, el primer arranque importa tus
proveedores, modelos y proveedor activo (sin tocar esa base) y lee tus claves del llavero donde ya estaban;
`hivecode provider import-legacy` lo repite. Sin ningún proveedor, la TUI abre el formulario para añadir uno.

Proveedores y claves: `hivecode provider list|models|limits|status|get|load|presets|add|use|remove|key|import-legacy`. La clave se resuelve en
este orden: `HIVECODE_API_KEY` → la variable que indique `key_env` del proveedor → el llavero del
sistema (servicio `hivecode`). Sin llavero (servidor, contenedor): `HIVECODE_SECRETS_FILE=/ruta`
(archivo `0600`). `config.json` nunca lleva claves.

## Comandos

| Comando | Para qué |
|---------|----------|
| `run [--headless] [--image RUTA] [--mode plan\|approval\|auto] [--resume ID \| --recover ID] <tarea>` | Una tarea. `--headless` emite NDJSON. |
| `history [--json]` / `rollback ID` | Historial de corridas y deshacer una integrada. |
| `provider …` / `mcp …` | Proveedores y servidores MCP (`<servidor>__<herramienta>`). |
| `skill list\|show\|match\|check` | Skills `SKILL.md` (las incluidas, las tuyas y las del proyecto). |
| `cron add\|list\|enable\|disable\|run` | Tareas programadas sobre el scheduler del SDK. |
| `init [--write]` | Genera/actualiza las instrucciones del proyecto. |
| `doctor` / `onboard` | Diagnóstico y primer arranque. |

## Modos

- `plan`: solo lectura; las herramientas que mutan se rechazan.
- `approval`: pregunta antes de cada herramienta que muta (en la TUI, con un modal).
- `auto`: ejecuta sin preguntar, dentro de la copia de git de la tarea.

## Documentación

Índice en [`docs/`](./docs/README.md): [arquitectura](./docs/architecture.md),
[modos](./docs/modes.md), [agente](./docs/harness.md), [skills](./docs/skills.md),
[TUI](./docs/tui.md), [desarrollo](./docs/development.md) y el
[estado del port a Rust](./docs/rust-port.md).
