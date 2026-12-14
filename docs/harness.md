# Agente

hivecode ejecuta **un agente**, BEE, con todas las herramientas de lectura y escritura. No hay rutas
por tipo de tarea, ni roles fijos, ni sub‑agentes, ni delegación: por qué, en
[`rust-port.md`](./rust-port.md).

## Comprobar el cambio
BEE ejecuta las pruebas, los tipos y la compilación del proyecto con `verify_run` (detecta el
ecosistema: Rust, Python, Node, Go, Java, .NET…) cuando le conviene; no hay un paso de verificación
ni ciclos de reparación impuestos.

## Presupuesto
Opcional: `HIVECODE_BUDGET_MODEL_CALLS|TOOL_CALLS|OUTPUT_TOKENS|MINUTES`. Sin ellas no hay tope
(el agente recibe señales de recursos, no límites ocultos). `HIVECODE_AGENT_MAX_TURNS` acota los
turnos (200 por defecto).

## Modo `plan`
Si la tarea pide cambios, BEE responde con un plan y termina con una línea `[PLAN]`; eso activa la
aprobación en la TUI (`/approve auto|review`, `/reject`).
