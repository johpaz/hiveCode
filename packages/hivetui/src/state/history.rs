#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Role {
    User,
    Assistant,
    System,
    Shell,
    Thinking,
}

impl From<&str> for Role {
    fn from(value: &str) -> Self {
        match value {
            "user" => Role::User,
            "system" => Role::System,
            "shell" => Role::Shell,
            "thinking" => Role::Thinking,
            _ => Role::Assistant,
        }
    }
}

#[derive(Debug, Clone)]
pub struct HistoryEntry {
    pub role: Role,
    pub content: String,
    pub agent: Option<String>,
    pub timestamp: Option<String>,
}

#[derive(Debug, Default, Clone)]
pub struct HistoryState {
    pub entries: Vec<HistoryEntry>,
    pub selected: Option<usize>,
    pub scroll: usize,
    /// Lo más que puede bajar el mensaje abierto, según el último dibujo (`None`: aún no se dibujó).
    /// El render lo escribe (solo tiene `&AppState`); el controlador lo usa para no pasarse del final
    /// y para saber cuándo seguir al mensaje siguiente.
    pub max_scroll: std::cell::Cell<Option<usize>>,
}
