/// Tab activo en el layout principal.
///
/// El orden de `ALL` **es** el orden de los atajos 1-5: `from_num` deriva del
/// índice, así que la lista del tabbar y la numeración no pueden desincronizarse.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum TabId {
    /// El chat: la conversación, la narración y el razonamiento. Es lo que se ve al abrir.
    #[default]
    Mesa,
    /// El plan, con sus fases.
    Plan,
    /// Diffs, archivos y checkpoints.
    Code,
    /// Veredictos, conflictos y seguridad.
    Review,
}

/// La lista canónica de vistas. El tabbar la consume; `from_num` deriva de aquí.
pub const ALL_TABS: [TabId; 4] = [
    TabId::Mesa,
    TabId::Plan,
    TabId::Code,
    TabId::Review,
];

impl TabId {
    pub fn from_num(n: u8) -> Option<Self> {
        if n == 0 {
            return None;
        }
        ALL_TABS.get((n - 1) as usize).copied()
    }

    pub fn from_name(s: &str) -> Option<Self> {
        let lower = s.to_lowercase();
        // Los comandos y la bienvenida anuncian `/layout plan|code|review`: los nombres en inglés
        // llevan a la misma vista que el slug en español.
        let lower = match lower.as_str() {
            "table" | "thought" | "mesa" => "chat",
            "code" => "codigo",
            "review" => "revision",
            other => other,
        }
        .to_string();
        ALL_TABS.iter().copied().find(|t| t.slug() == lower)
    }

    /// Identificador estable para `/layout` y para IPC. No cambia aunque la
    /// etiqueta se traduzca.
    pub fn slug(&self) -> &'static str {
        match self {
            TabId::Plan => "plan",
            TabId::Mesa => "chat",
            TabId::Code => "codigo",
            TabId::Review => "revision",
        }
    }

    /// Etiqueta del tabbar. En español: el proyecto es 100 % en español.
    pub fn label(&self) -> &'static str {
        match self {
            TabId::Plan => "PLAN",
            TabId::Mesa => "CHAT",
            TabId::Code => "CÓDIGO",
            TabId::Review => "REVISIÓN",
        }
    }

    pub fn num(&self) -> u8 {
        ALL_TABS
            .iter()
            .position(|t| t == self)
            .map(|i| (i + 1) as u8)
            .unwrap_or(1)
    }
}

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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_shortcut_numbers_follow_the_canonical_order() {
        // `TABS` en el tabbar y `ALL_TABS` aquí no pueden divergir: si lo
        // hicieran, la tecla 3 abriría una vista distinta a la que dice el
        // tabbar.
        for (i, tab) in ALL_TABS.iter().enumerate() {
            assert_eq!(tab.num(), (i + 1) as u8, "{tab:?} deberia ser {}", i + 1);
            assert_eq!(TabId::from_num((i + 1) as u8), Some(*tab));
        }
    }

    #[test]
    fn from_num_rejects_zero_and_out_of_range() {
        assert_eq!(TabId::from_num(0), None);
        assert_eq!(TabId::from_num(7), None);
        assert_eq!(TabId::from_num(255), None);
    }

    #[test]
    fn the_spanish_slugs_round_trip() {
        // `/layout mesa` y `/layout MESA` tienen que abrir lo mismo.
        for tab in ALL_TABS {
            assert_eq!(TabId::from_name(tab.slug()), Some(tab));
            assert_eq!(TabId::from_name(&tab.slug().to_uppercase()), Some(tab));
        }
        assert_eq!(
            TabId::from_name("dashboard"),
            None,
            "el nombre viejo no debe revivir"
        );
        assert_eq!(TabId::from_name("focus"), None);
    }

    #[test]
    fn every_label_is_uppercase_and_free_of_english_view_names() {
        // El tabbar es lo primero que ve el usuario: si aparece una etiqueta en
        // ingles, el proyecto deja de ser 100 % español.
        let english = [
            "FOCUS",
            "CODE",
            "REVIEW",
            "DASHBOARD",
            "WORKERS",
            "SETTINGS",
        ];
        for tab in ALL_TABS {
            let label = tab.label();
            assert!(
                !label.chars().any(|c| c.is_lowercase()),
                "{label} no esta en mayusculas"
            );
            for word in english {
                assert_ne!(label, word, "la etiqueta {label} sigue en ingles");
            }
        }
        // Los acentos se conservan: "CÓDIGO" y "REVISIÓN" no son "CODIGO".
        assert_eq!(TabId::Code.label(), "CÓDIGO");
        assert_eq!(TabId::Review.label(), "REVISIÓN");
    }

    #[test]
    fn the_labels_fit_in_a_single_tab_slot() {
        // "CODIGO" y "REVISION" llevan acento: el ancho se cuenta en celdas, y
        // una etiqueta mas ancha que su slot parte el tabbar.
        for tab in ALL_TABS {
            let label = tab.label();
            assert!(
                crate::ui::text::cell_width(label) <= 8,
                "{label} es muy ancho"
            );
        }
    }

    #[test]
    fn swarm_is_the_landing_view() {
        // La vista que responde "¿que esta pasando ahora?" debe ser la primera.
        assert_eq!(TabId::default(), TabId::Mesa);
        assert_eq!(TabId::default().num(), 1);
    }

    #[test]
    fn layout_accepts_the_names_the_help_advertises() {
        // `/layout plan|code|review` es lo que anuncian la bienvenida y el popup de comandos.
        assert_eq!(TabId::from_name("code"), Some(TabId::Code));
        assert_eq!(TabId::from_name("review"), Some(TabId::Review));
        assert_eq!(TabId::from_name("plan"), Some(TabId::Plan));
        assert_eq!(TabId::from_name("revision"), Some(TabId::Review));
        assert_eq!(TabId::from_name("CODIGO"), Some(TabId::Code));
        assert_eq!(TabId::from_name("nada"), None);
    }
}
