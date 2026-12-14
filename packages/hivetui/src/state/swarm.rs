//! Telemetría del enjambre: qué herramienta está corriendo cada agente y qué
//! agente está esperando a qué.
//!
//! Hasta ahora la TUI recibía `current_action`, un texto libre que el backend
//! llenaba con `"ejecutando <phase>"` — no decía qué herramienta corría, ni
//! cuánto duraba, ni por qué un agente se detendría. Estos eventos son el
//! pulso real del enjambre.
//!
//! El par `tool_call` / `tool_done` se empareja por `call_id`. Eso importa:
//! `call_id` es la única forma de saber que una llamada **empezó** sin cerrar,
//! lo que la distingue de una que terminó de verdad y de una que se perdió.

use std::collections::HashMap;

/// Actividad legible de un agente, reutilizando la clasificación que ya existía
/// en el backend (`toolToBeeState`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum BeeState {
    Thinking,
    Searching,
    Reading,
    Writing,
    Executing,
    Done,
    Error,
    Unknown,
}

impl BeeState {
    pub fn from_str(raw: &str) -> Self {
        match raw {
            "thinking" => BeeState::Thinking,
            "searching" => BeeState::Searching,
            "reading" => BeeState::Reading,
            "writing" => BeeState::Writing,
            "executing" => BeeState::Executing,
            "done" => BeeState::Done,
            "error" => BeeState::Error,
            _ => BeeState::Unknown,
        }
    }

    pub fn glyph(self) -> &'static str {
        match self {
            BeeState::Reading => "◍",
            BeeState::Writing => "✎",
            BeeState::Executing => "⚙",
            BeeState::Searching => "⌕",
            BeeState::Thinking => "◐",
            BeeState::Done => "✓",
            BeeState::Error => "✗",
            // Un estado desconocido no debe inventarse: se muestra como
            // actividad genérica, nunca como un error.
            BeeState::Unknown => "◌",
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            BeeState::Reading => "leyendo",
            BeeState::Writing => "escribiendo",
            BeeState::Executing => "ejecutando",
            BeeState::Searching => "buscando",
            BeeState::Thinking => "pensando",
            BeeState::Done => "listo",
            BeeState::Error => "falló",
            BeeState::Unknown => "activo",
        }
    }

    /// Color de la actividad. Vive aquí y no en el widget porque el mismo
    /// estado se pinta igual en la tarjeta del enjambre y en el stream de MESA.
    pub fn color(self) -> crate::term::Color {
        use crate::term::{AMBER, BLUE, CYAN, GREEN, RED, SECONDARY, WHITE};
        match self {
            BeeState::Reading => CYAN,
            BeeState::Writing => AMBER,
            BeeState::Executing => BLUE,
            BeeState::Searching => SECONDARY,
            BeeState::Error => RED,
            BeeState::Done => GREEN,
            BeeState::Thinking | BeeState::Unknown => WHITE,
        }
    }
}

/// Una llamada en vuelo.
#[derive(Debug, Clone)]
pub struct ToolCall {
    pub call_id: String,
    pub agent: String,
    pub tool: String,
    pub args_summary: String,
    pub bee_state: BeeState,
    /// Reloj del backend al empezar. No es local a propósito: comparar contra
    /// un reloj de la TUI daría duraciones negativas si los dos procesos no
    /// comparten reloj.
    pub started_at: u64,
    /// `true` una vez que llegó su `tool_done`. Una llamada que queda en `false`
    /// para siempre es una llamada **perdida**, y la UI debe poder decirlo en
    /// vez de mostrar un spinner eterno.
    pub settled: bool,
    pub ok: Option<bool>,
    pub duration_ms: Option<u64>,
}

/// Las llamadas a herramientas en vuelo, para mostrar la actividad en vivo del chat.
#[derive(Debug, Clone, Default)]
pub struct SwarmState {
    /// Llamadas en vuelo por `call_id`.
    pub in_flight: HashMap<String, ToolCall>,
}

impl SwarmState {
    pub fn start_call(&mut self, call: ToolCall) {
        self.in_flight.insert(call.call_id.clone(), call);
    }

    /// Cierra una llamada. `false` si no estaba en vuelo (su `tool_call` se perdió en el transporte).
    pub fn settle_call(&mut self, call_id: &str, _ok: bool, _duration_ms: u64) -> bool {
        self.in_flight.remove(call_id).is_some()
    }

    /// El agente terminó (bien o mal): nada suyo puede seguir en vuelo. Si el backend abortó o la
    /// herramienta lanzó, el `tool_done` nunca llega y sin esto la actividad quedaría pegada.
    pub fn release_agent(&mut self, agent: &str, _ok: bool) {
        self.in_flight.retain(|_, call| call.agent != agent);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn call(id: &str, agent: &str) -> ToolCall {
        ToolCall {
            call_id: id.to_string(),
            agent: agent.to_string(),
            tool: "fs_read".to_string(),
            args_summary: String::new(),
            bee_state: BeeState::Reading,
            started_at: 1,
            settled: false,
            ok: None,
            duration_ms: None,
        }
    }

    #[test]
    fn a_call_is_in_flight_until_it_settles_and_a_lost_one_is_reported() {
        let mut swarm = SwarmState::default();
        swarm.start_call(call("c1", "bee"));
        assert_eq!(swarm.in_flight.len(), 1);
        assert!(swarm.settle_call("c1", true, 10));
        assert!(swarm.in_flight.is_empty());
        assert!(
            !swarm.settle_call("c1", true, 10),
            "ya cerrada: se perdió su inicio"
        );
    }

    #[test]
    fn releasing_an_agent_drops_only_its_calls() {
        let mut swarm = SwarmState::default();
        swarm.start_call(call("c1", "bee"));
        swarm.start_call(call("c2", "otro"));
        swarm.release_agent("bee", true);
        assert_eq!(swarm.in_flight.len(), 1);
        assert!(swarm.in_flight.contains_key("c2"));
    }

    #[test]
    fn an_unknown_bee_state_has_its_own_glyph() {
        assert_eq!(BeeState::from_str("banana"), BeeState::Unknown);
        assert_ne!(BeeState::Unknown.glyph(), BeeState::Error.glyph());
        assert_eq!(BeeState::Unknown.label(), "activo");
    }
}
