# Benchmark de HiveCode

> **Histórico.** Mide la versión 0.1.5 con el enjambre (`--swarm`), que se retiró en 0.2.0 (ver `docs/rust-port.md`, «Rediseño 0.2.0»). Las cifras no describen el binario actual.

Medición del 20 de noviembre de 2026 de HiveCode 0.1.5 en Rust, compilado en release
desde el árbol de trabajo sobre `e9b8455`, incluidos los cambios locales. Las
corridas con un proveedor real usaron DeepSeek con `deepseek-flash`.

Las seis corridas iniciales pasaron **168/168 pruebas ocultas** y todas sus
pruebas propias.

## Corridas iniciales de Rust

| Tarea | Corrida | Tiempo (min) | Tokens de entrada | Tokens de salida | Llamadas al modelo | Llamadas a herramientas | Pruebas ocultas | Pruebas propias (pasan/fallan) | Errores de tipos `strict` | Integración |
|---|---:|---:|---:|---:|---:|---:|---:|---:|---:|---|
| `inventario` | 1 | 1,72 | 425 316 | 19 684 | 23 | 32 | 31/31 | 22/0 | 0 | Sí |
| `inventario` | 2 | 1,49 | 246 425 | 18 773 | 14 | 23 | 31/31 | 34/0 | 0 | Sí |
| `inventario` | 3 | 2,05 | 514 744 | 22 198 | 23 | 27 | 31/31 | 26/0 | 0 | Sí |
| `tareas` | 1 | 1,53 | 313 140 | 18 727 | 19 | 29 | 25/25 | 19/0 | 0 | Sí |
| `tareas` | 2 | 1,62 | 285 264 | 23 237 | 13 | 25 | 25/25 | 17/0 | 0 | Sí |
| `tareas` | 3 | 2,01 | 449 448 | 23 779 | 21 | 32 | 25/25 | 19/0 | 0 | Sí |

## Método

- Prompts y evaluadores originales de `32bd89f` en `bench/tasks/{inventario,tareas}`.
  Cada corrida empezó en un repositorio vacío con un commit inicial y un perfil aislado.
  Los controles dieron 0/31 y 0/25 en blanco y 31/31 y 25/25 con las soluciones de referencia.
- Binario de `cargo build --release --locked --offline -p hivecode-app`, ejecutado con
  `run --headless --mode auto --swarm --no-web --allow bun --root <proyecto>`.
  El tiempo va del arranque del agente a su salida. Las pruebas del evaluador se corrieron después.
- Los tokens y llamadas de Rust provienen del presupuesto compartido en el evento de cierre.
  El coste facturado en USD quedó sin dato. La medición corresponde al flujo de agente headless.
- Tres corridas iniciales por tarea. Las cifras reflejan la ruta de ejecución
  del agente y la variabilidad del proveedor.

SHA-256 del binario medido: `7e643222a95ffd9bf01514453f664ca39e14f45e2c8c24fd45b884ffc6c4df79`.

## Diagnóstico del tiempo de ejecución

Se comparó el Rust de `e9b8455` con el árbol local, compilados en release con el mismo SDK
(`5e4f82b`). Se añadieron temporizadores a copias aisladas de ambos builds para medir
la preparación, las respuestas del proveedor, las herramientas, el SDK y la integración.

Con **12 pares** de corridas y un proveedor local que devolvió las mismas 13 respuestas
en cada corrida, las medianas fueron **172 ms** para la referencia Rust y **176 ms**
para el árbol local. La mediana del cambio por par fue de **2,89 ms**.

Con DeepSeek, las llamadas al modelo ocuparon **88,76–99,24 %**
del tiempo total. Cada fila es una corrida con un proyecto y un perfil nuevos.

| Tarea | Build de Rust | Total (s) | Modelo (s) | Herramientas (s) | SDK (s) | Llamadas al modelo | Tokens de salida | Pruebas ocultas |
|---|---|---:|---:|---:|---:|---:|---:|---:|
| `inventario` | Referencia | 112,22 | 111,37 | 0,29 | 0,30 | 15 | 23 247 | 31/31 |
| `inventario` | Local | 102,77 | 91,21 | 9,05 | 1,11 | 17 | 19 802 | 31/31 |
| `tareas` | Referencia | 114,53 | 113,18 | 0,63 | 0,36 | 14 | 24 645 | 25/25 |
| `tareas` | Local | 118,91 | 116,52 | 1,60 | 0,44 | 21 | 22 624 | 25/25 |

Las corridas con DeepSeek tuvieron distintas secuencias de herramientas y longitudes de
respuesta. Una corrida por build y tarea permite localizar el tiempo con la
variación propia de la ejecución remota.
En el inventario actual, tres ejecuciones de `bun test` sumaron 8,83 s dentro del agente.

El primer intento de `tareas` del árbol local recibió SIGTERM al limpiar un servidor de
pruebas. El patrón de búsqueda también aparecía en el prompt pasado como argumento al CLI.
La tabla usa el par repetido con el mismo prompt leído desde un archivo y procesos aislados.
Ese primer intento también invirtió 30 s en un comando de prueba que agotó su plazo.
Una prueba con respuestas fijas reprodujo que el evento `tool_done` comunica `ok: true`
para un timeout y para un código de salida 7. El resultado que recibe el modelo sí contiene
`timed_out` y `exit_code`. El evento de progreso evalúa únicamente el campo `ok`.

### Reintentos observados

- En las seis corridas del benchmark original, `fs_write` falló **15 veces** al intentar
  escribir en un directorio inexistente sin `create_dirs: true`. Las 15 escrituras
  tuvieron éxito al reintentarse en la misma ruta con el parámetro.
- BEE ejecutó `bun test` o `verify_run` entre 2 y 7 veces por corrida, antes de la
  verificación final del harness. Las seis corridas siguieron la ruta `scoped` y
  registraron cero delegaciones y cero ciclos de reparación del harness.

## A/B de la corrección de herramientas

Los builds de release se prepararon a partir del mismo árbol local con el SDK
`5e4f82b`. El build corregido añade el valor predeterminado de `create_dirs` a
`fs_write` y basa el estado de `command_run` en el código de salida y el timeout.
Pasaron las 11 pruebas del host con un proveedor falso, incluidos los modos de
ejecución y los estados de comando. [Pruebas](../crates/hivecode-host/tests/turn.rs)

Se alternó el orden de los builds en tres pares por tarea con `deepseek-flash`.
Cada corrida usó un Git vacío, un perfil nuevo y un espacio de procesos aislado.
El prompt se leyó desde un archivo en ambos builds de medición. Los prompts y
evaluadores originales se reutilizaron desde `32bd89f`. Los tiempos excluyen
la evaluación posterior del código generado.

| Tarea | Build | Tiempo mediano y rango (s) | Llamadas al modelo (mediana) | Reintentos de carpetas | Fallos de escritura | Ocultas | Corridas con pruebas propias verdes |
|---|---|---:|---:|---:|---:|---:|---:|
| `inventario` | Anterior | 109,59 · 92,61–141,50 | 24 | 6 | 6 | 62/93 | 2/3 |
| `inventario` | Corregido | 95,21 · 92,27–107,31 | 17 | 0 | 0 | 62/93 | 2/3 |
| `tareas` | Anterior | 110,28 · 108,03–117,01 | 21 | 3 | 3 | 50/75 | 2/3 |
| `tareas` | Corregido | 101,77 · 72,87–103,17 | 15 | 0 | 0 | 75/75 | 3/3 |

Se cuenta como reintento de carpeta una escritura fallida sin `create_dirs`
seguida de una escritura exitosa con `create_dirs: true` en la misma ruta.
El tiempo se mide hasta la salida del CLI, incluido cuando se alcanza el límite
de llamadas. Las llamadas se toman del presupuesto del SDK, recuperado del
perfil temporal si la corrida terminó antes del evento de cierre.
Las pruebas ocultas se ejecutan sobre el proyecto de destino, donde queda lo
que HiveCode integró. Las corridas interrumpidas conservan su resultado.
Un plazo agotado por el evaluador se indica en el detalle y aporta cero aprobadas.
Se repitió una corrida preliminar al detectar que una compilación de referencia
había reutilizado un binario con trazas del diagnóstico anterior.

| Tarea | Par | Build | Tiempo (s) | Llamadas al modelo | Reintentos de carpetas | Ocultas (pasan/fallan) | Propias (pasan/fallan) | Estado |
|---|---:|---|---:|---:|---:|---:|---:|---|
| `inventario` | 1 | Anterior | 141,50 | 24 | 3 | 31/0 | 28/0 | integrated |
| `inventario` | 1 | Corregido | 107,31 | 24 | 0 | 0/31 | 0/0 | Límite de llamadas del SDK |
| `inventario` | 2 | Anterior | 92,61 | 16 | 1 | 31/0 | 25/0 | integrated |
| `inventario` | 2 | Corregido | 95,21 | 17 | 0 | 31/0 | 20/0 | integrated |
| `inventario` | 3 | Anterior | 109,59 | 24 | 2 | 0/31 | 0/0 | Límite de llamadas del SDK |
| `inventario` | 3 | Corregido | 92,27 | 15 | 0 | 31/0 | 36/0 | integrated |
| `tareas` | 1 | Anterior | 108,03 | 15 | 1 | 25/0 | 17/0 | integrated |
| `tareas` | 1 | Corregido | 101,77 | 15 | 0 | 25/0 | 17/0 | integrated |
| `tareas` | 2 | Anterior | 117,01 | 23 | 1 | Plazo agotado | 0/0 | Resultados repetidos |
| `tareas` | 2 | Corregido | 103,17 | 18 | 0 | 25/0 | 23/0 | integrated |
| `tareas` | 3 | Anterior | 110,28 | 21 | 1 | 25/0 | 19/0 | integrated |
| `tareas` | 3 | Corregido | 72,87 | 11 | 0 | 25/0 | 19/0 | integrated |

SHA-256 de los binarios medidos.

- Anterior `0237aaf3425d268066b5b0b0687bbae320c346407fc1360e62516a5590a72f9b`.
- Corregido `13a300935d5f46d01130b94e7f77c64906bb25594d4f6f01c1209c10c5936a87`.

## Comprobación del plazo de comandos

El límite anterior de 30 s no figuraba en el esquema que veía el modelo. En una
corrida de `inventario`, el SDK rechazó tres intentos de `bun test` con 180, 120 y 60 s.
En una de `tareas`, rechazó `bun test` con 180 s y dos intentos de `bun install`
con 120 y 60 s. Los rechazos ocurrían antes de ejecutar cada comando y provocaban
nuevas llamadas al modelo. Con el nuevo plazo predeterminado de 180 s,
el máximo de 600 s y ambos valores visibles al modelo, una corrida de comprobación
con DeepSeek integró el proyecto en **85,47 s**, con **16 llamadas al modelo**,
**25/25 pruebas ocultas** y cero rechazos por superar el plazo permitido. El
modelo ejecutó `bun test` con 180 s. La corrida anterior había tardado 90,96 s
con 19 llamadas. Estas cifras corresponden a una corrida por configuración.

## Validación del build actual

Se repitieron las dos tareas con el plazo predeterminado de 3 minutos y el
máximo de 10 minutos. Pasaron las 11 pruebas del host.

| Tarea | Total (s) | Proveedor (s) | Llamadas al modelo | Ocultas | Propias |
|---|---:|---:|---:|---:|---:|
| `inventario` | 122,75 | 115,99 | 15 | 31/31 | 39/39 |
| `tareas` | 133,65 | 127,35 | 21 | 25/25 | 20/20 |

Ambos proyectos se integraron. En las dos corridas, `bun test` se ejecutó con
un plazo de 5 minutos y todos los plazos solicitados estuvieron dentro del
máximo permitido. El tramo del proveedor ocupó entre el 94 % y el 95 % del
tiempo total de estas dos corridas.

## A/B de la regla de cierre

Se compararon dos builds de Rust del mismo árbol en release con `deepseek-flash`,
tres pares alternados por tarea y los prompts y evaluadores originales. Cada corrida
partió de un repositorio vacío y un perfil aislado. El tiempo excluye el evaluador.

| Tarea | Build | Mediana y rango (s) | Llamadas al modelo (mediana) | Rondas de verificación tras el primer verde (mediana) | Integraciones | Ocultas aprobadas |
|---|---|---:|---:|---:|---:|---:|
| `inventario` | Anterior | 102,74 · 67,62–109,47 | 15 | 5 | 3/3 | 93/93 |
| `inventario` | Regla de cierre | 72,56 · 68,49–90,30 | 13 | 3 | 3/3 | 93/93 |
| `tareas` | Anterior | 85,00 · 82,12–100,31 | 12 | 4 | 2/3 | 50/75 |
| `tareas` | Regla de cierre | 113,07 · 81,03–140,63 | 23 | 2 | 3/3 | 75/75 |

La regla redujo las rondas de verificación posteriores al primer verde en
ambas tareas. En `tareas`, el primer verde pasó de la ronda 6 a la 13 en la
mediana. Las dos corridas más largas dedicaron más rondas a construir o corregir
el proyecto antes del primer verde. La mediana de llamadas totales de
`tareas` subió, por lo que no se cumplió el criterio completo de rendimiento.

Se contó una ronda posterior si pidió pruebas, chequeos de tipos o una ejecución de
comprobación manual después del primer resultado verde de pruebas. Las comprobaciones
manuales se identificaron por el comando registrado. La cifra incluye verificaciones
justificadas por cambios posteriores. Si el primer verde fue el del harness, se registró
cero rondas posteriores. Las corridas sin verde se indican con un guion y quedan fuera
de esa mediana. Las llamadas totales incluyen las corridas que llegaron a un límite.

| Tarea | Par | Build | Tiempo (s) | Llamadas | Primer verde | Rondas de verificación posteriores | Ocultas (pasan/fallan) | Estado |
|---|---:|---|---:|---:|---|---:|---:|---|
| `inventario` | 1 | Anterior | 67,62 | 9 | 6 | 2 | 31/0 | Integrado |
| `inventario` | 1 | Regla de cierre | 72,56 | 13 | 6 | 3 | 31/0 | Integrado |
| `inventario` | 2 | Anterior | 102,74 | 15 | 7 | 5 | 31/0 | Integrado |
| `inventario` | 2 | Regla de cierre | 90,30 | 12 | 5 | 3 | 31/0 | Integrado |
| `inventario` | 3 | Anterior | 109,47 | 21 | 6 | 11 | 31/0 | Integrado |
| `inventario` | 3 | Regla de cierre | 68,49 | 15 | 5 | 5 | 31/0 | Integrado |
| `tareas` | 1 | Anterior | 100,31 | 12 | 5 | 4 | 25/0 | Integrado |
| `tareas` | 1 | Regla de cierre | 113,07 | 23 | 13 | 5 | 25/0 | Integrado |
| `tareas` | 2 | Anterior | 82,12 | 12 | 6 | 4 | 25/0 | Integrado |
| `tareas` | 2 | Regla de cierre | 81,03 | 8 | 5 | 1 | 25/0 | Integrado |
| `tareas` | 3 | Anterior | 85,00 | 12 | 6 | 3 | Plazo agotado | Resultados repetidos |
| `tareas` | 3 | Regla de cierre | 140,63 | 24 | 16 | 2 | 25/0 | Integrado |
