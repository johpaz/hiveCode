#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum ReplMode {
    Plan,
    Approval,
    #[default]
    Auto,
}

impl ReplMode {
    pub fn label(&self) -> &'static str {
        match self {
            ReplMode::Plan => "PLAN",
            ReplMode::Approval => "APROBACION",
            ReplMode::Auto => "AUTO",
        }
    }

    pub fn next(&self) -> ReplMode {
        match self {
            ReplMode::Plan => ReplMode::Approval,
            ReplMode::Approval => ReplMode::Auto,
            ReplMode::Auto => ReplMode::Plan,
        }
    }

    pub fn as_str(&self) -> &'static str {
        match self {
            ReplMode::Plan => "plan",
            ReplMode::Approval => "approval",
            ReplMode::Auto => "auto",
        }
    }
}

impl From<&str> for ReplMode {
    fn from(value: &str) -> Self {
        match value {
            "approval" => ReplMode::Approval,
            "auto" => ReplMode::Auto,
            _ => ReplMode::Plan,
        }
    }
}

#[derive(Debug, Clone)]
pub struct CoordinatorContext {
    pub provider: String,
    pub model: String,
    pub window: Option<u64>,
    pub input_tokens: Option<u64>,
    pub estimated: bool,
}

#[derive(Debug, Clone)]
pub struct SessionState {
    pub mode: ReplMode,
    pub provider: String,
    pub model: String,
    pub project_name: String,
    pub project_path: String,
    pub session_id: String,
    pub version: String,
    pub task_count: u32,
    pub token_count: u64,
    pub coordinator_context: Option<CoordinatorContext>,
    pub workers: Vec<String>,
}

impl SessionState {
    /// Provider y modelo con los que trabaja el coordinador (BEE): lo que la configuración de su
    /// agente resuelve, no el provider por defecto de la sesión. Hasta que llega el contexto del
    /// coordinador se usa el de la sesión.
    pub fn coordinator_provider(&self) -> &str {
        self.coordinator_context
            .as_ref()
            .map_or(self.provider.as_str(), |ctx| ctx.provider.as_str())
    }

    pub fn coordinator_model(&self) -> &str {
        self.coordinator_context
            .as_ref()
            .map_or(self.model.as_str(), |ctx| ctx.model.as_str())
    }
}

impl Default for SessionState {
    fn default() -> Self {
        Self {
            mode: ReplMode::Auto,
            provider: String::new(),
            model: String::new(),
            project_name: "hivetui".to_string(),
            project_path: std::env::current_dir()
                .map(|path| path.display().to_string())
                .unwrap_or_default(),
            session_id: String::new(),
            version: env!("CARGO_PKG_VERSION").to_string(),
            task_count: 0,
            token_count: 0,
            coordinator_context: None,
            workers: Vec::new(),
        }
    }
}
