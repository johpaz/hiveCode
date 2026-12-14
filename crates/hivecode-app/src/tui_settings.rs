//! The settings hub of the TUI (`F2`): providers, models, agents and MCP servers.
//!
//! The hub is driven by slash commands (`/provider remove ID`, `/mcp disable ID`, ...) and by two
//! messages (`modal_submit` for the forms this side opens, `provider_activate` for choosing a provider
//! and typing its key). Everything here edits the same files the `hivecode provider|mcp` commands do,
//! then sends the hub a fresh `settings_data`. What the Rust version does not have (skills, GitHub,
//! Telegram) is said in the history instead of being silently ignored.
use crate::profiles;
use crate::tui::TuiUi;
use hivecode_config::{Config, McpFile, ProviderConfig, Secrets, default_secrets, find_key};
use serde_json::{Value, json};
use std::{collections::HashMap, path::PathBuf, sync::Arc};

#[derive(Clone)]
pub struct Settings {
    home: PathBuf,
    secrets: Arc<dyn Secrets>,
    /// When each provider's model list was last asked for, so opening the hub does not hammer it.
    synced: Arc<std::sync::Mutex<HashMap<String, std::time::Instant>>>,
}

/// Models being loaded right now. A message waits for them: asking again while the backend is still
/// loading would make the SDK request the same load a second time.
static LOADING: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);

/// Which model of which provider is loading and what its row in the Models modal says
/// (`Cargando 12s`): `(provider, model, text)`.
static LOAD_ROW: std::sync::Mutex<Option<(String, String, String)>> = std::sync::Mutex::new(None);

fn set_load_row(row: Option<(String, String, String)>) {
    *LOAD_ROW.lock().unwrap_or_else(|e| e.into_inner()) = row;
}

pub fn model_loading() -> bool {
    LOADING.load(std::sync::atomic::Ordering::SeqCst) > 0
}

/// How often the hub re-reads a provider's list of models.
const SYNC_EVERY: std::time::Duration = std::time::Duration::from_secs(600);

fn env(name: &str) -> Option<String> {
    std::env::var(name).ok()
}

fn field(key: &str, label: &str, placeholder: &str, required: bool) -> Value {
    json!({"key": key, "label": label, "placeholder": placeholder, "required": required})
}

impl Settings {
    pub fn new(home: PathBuf) -> Self {
        Self {
            home,
            secrets: Arc::from(default_secrets(&env)),
            synced: Arc::default(),
        }
    }

    /// Reads, in the background, the models each provider with a key offers (`GET /models`), keeps
    /// them in the config when the provider has none yet, and refreshes the hub. A provider that cannot list its
    /// models (no such route, bad key, offline) keeps what it had. Not done when `HIVECODE_API_KEY`
    /// is set: that one key overrides every provider's own and must not be sent to all of them.
    pub fn sync_models(&self, ui: &Arc<crate::tui::TuiUi>) {
        if env("HIVECODE_API_KEY").is_some_and(|k| !k.is_empty()) {
            return;
        }
        let Ok(config) = Config::load(&self.home) else {
            return;
        };
        let due: Vec<String> = {
            let mut synced = self.synced.lock().unwrap_or_else(|e| e.into_inner());
            let due: Vec<String> = config
                .providers
                .keys()
                // A list the person already has (curated, or saved with `--save`) is never replaced.
                .filter(|name| config.providers[*name].models.is_empty())
                .filter(|name| synced.get(*name).is_none_or(|t| t.elapsed() >= SYNC_EVERY))
                .filter(|name| {
                    let resolved = config.resolve(Some(name)).ok().flatten();
                    find_key(resolved.as_ref(), self.secrets.as_ref(), &env).is_some()
                })
                .cloned()
                .collect();
            for name in &due {
                synced.insert(name.clone(), std::time::Instant::now());
            }
            due
        };
        if due.is_empty() {
            return;
        }
        let (me, ui) = (self.clone(), ui.clone());
        std::thread::spawn(move || {
            let mut changed = false;
            for name in due {
                let Ok(config) = Config::load(&me.home) else {
                    continue;
                };
                let Ok((_, _, ids)) = crate::commands::fetch_models(&config, Some(&name)) else {
                    continue;
                };
                if ids.is_empty() {
                    continue;
                }
                // Read the config again: the person may have changed it while the request ran.
                let Ok(mut fresh) = Config::load(&me.home) else {
                    continue;
                };
                if let Some(provider) = fresh.providers.get_mut(&name)
                    && provider.models.is_empty()
                {
                    provider.models = ids;
                    changed |= fresh.save(&me.home).is_ok();
                }
            }
            if changed {
                ui.settings(me.data());
            }
        });
    }

    /// The payload of `settings_data`.
    pub fn data(&self) -> Value {
        let config = Config::load(&self.home).unwrap_or_default();
        let providers: Vec<Value> = config
            .providers
            .iter()
            .map(|(name, p)| {
                let resolved = config.resolve(Some(name)).ok().flatten();
                let model = p.model.clone().unwrap_or_default();
                let mut models = p.models.clone();
                if !model.is_empty() && !models.contains(&model) {
                    models.insert(0, model.clone());
                }
                let (loading_model, loading_text) = LOAD_ROW
                    .lock()
                    .unwrap_or_else(|e| e.into_inner())
                    .as_ref()
                    .filter(|(provider, _, _)| provider == name)
                    .map(|(_, model, text)| (model.clone(), text.clone()))
                    .unwrap_or_default();
                json!({"id": name, "name": name, "model": model,
                    "loading_model": loading_model, "loading_text": loading_text,
                    "is_active": config.active.as_deref() == Some(name),
                    "has_key": find_key(resolved.as_ref(), self.secrets.as_ref(), &env).is_some(),
                    "browser_login": false,
                    "models": models,
                    "model_names": {}})
            })
            .collect();
        let active = config.resolve(None).ok().flatten();
        let (provider, model) = active
            .map(|a| (a.name, a.provider.model.unwrap_or_default()))
            .unwrap_or_default();
        let agents: Vec<Value> = profiles::all()
            .iter()
            .map(|p| {
                let permission = match p.id {
                    "bee" => "write_workspace",
                    _ => "read_only",
                };
                json!({"id": p.id, "name": p.name, "provider": provider, "model": model, "permission_profile": permission})
            })
            .collect();
        let mcp_file = McpFile::load(&self.home).ok();
        let mcp: Vec<Value> = mcp_file
            .iter()
            .flat_map(|f| f.names())
            .filter_map(|name| {
                let server = mcp_file.as_ref()?.get(&name)?.clone();
                let target = server["url"].as_str().map(str::to_owned).unwrap_or_else(|| {
                    format!("{} {}", server["command"].as_str().unwrap_or(""), server["args"].as_array().map(|a| a.iter().filter_map(Value::as_str).collect::<Vec<_>>().join(" ")).unwrap_or_default())
                        .trim()
                        .to_owned()
                });
                Some(json!({"id": name, "name": name, "url": target, "enabled": server["enabled"] != false,
                    "has_headers": server.get("headers").is_some_and(|h| h.as_object().is_some_and(|o| !o.is_empty()))}))
            })
            .collect();
        json!({"providers": providers, "agents": agents, "mcp": mcp, "skills": [],
            "github_connected": false, "github_repo": null, "telegram_active": false})
    }

    fn done(&self, ui: &TuiUi, message: &str) {
        ui.history("system", message);
        ui.settings(self.data());
    }
    fn failed(&self, ui: &TuiUi, error: impl std::fmt::Display) {
        ui.history("system", &format!("(×ᴗ×) {error}"));
    }

    fn change_config(
        &self,
        ui: &TuiUi,
        change: impl FnOnce(&mut Config) -> hivecode_config::Result<String>,
    ) {
        let outcome = Config::load(&self.home).and_then(|mut config| {
            let message = change(&mut config)?;
            config.save(&self.home)?;
            Ok(message)
        });
        match outcome {
            Ok(message) => self.done(ui, &message),
            Err(error) => self.failed(ui, error),
        }
    }
    fn change_mcp(
        &self,
        ui: &TuiUi,
        change: impl FnOnce(&mut McpFile) -> hivecode_config::Result<String>,
    ) {
        let outcome = McpFile::load(&self.home).and_then(|mut file| {
            let message = change(&mut file)?;
            file.save(&self.home)?;
            Ok(message)
        });
        match outcome {
            Ok(message) => self.done(ui, &message),
            Err(error) => self.failed(ui, error),
        }
    }

    /// After a model is chosen: if its backend has to load it (HiveAgents), shows a loader until it is
    /// ready, so the person starts working when it is. Other providers have nothing to load.
    fn load_model(&self, ui: &Arc<TuiUi>, provider: &str, model: &str) {
        let Ok(config) = Config::load(&self.home) else {
            return;
        };
        let managed = config.providers.get(provider).is_some_and(|p| {
            p.preset.as_deref() == Some("hiveagents") && p.model.as_deref() == Some(model)
        });
        if !managed {
            return;
        }
        let (ui, provider, model) = (ui.clone(), provider.to_owned(), model.to_owned());
        ui.status(true, &format!("Cargando {model}…"));
        LOADING.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
        // The modal shows the load in the model's own row, not only in the bottom bar.
        let me = self.clone();
        set_load_row(Some((provider.clone(), model.clone(), "Cargando…".into())));
        ui.settings(me.data());
        std::thread::spawn(move || {
            let mut shown = 0;
            let mut row_secs = 0;
            let mut said = String::new();
            let outcome = crate::commands::hiveagents_load(
                &config,
                &provider,
                &model,
                None,
                &mut |secs, why| {
                    // What the server answers when it refuses the load is told once in the history,
                    // so the person sees why it waits; the status line only counts the seconds.
                    if let Some(why) = why
                        && said != why
                    {
                        said = why.to_owned();
                        ui.history(
                            "system",
                            &format!("⏳ el servidor no acepta cargar {model} todavía: {why}"),
                        );
                    }
                    if secs != row_secs {
                        row_secs = secs;
                        set_load_row(Some((
                            provider.clone(),
                            model.clone(),
                            format!("Cargando {secs}s"),
                        )));
                        ui.settings(me.data());
                    }
                    if secs >= shown + 3 {
                        shown = secs;
                        ui.status(true, &format!("Cargando {model}… {secs} s"));
                    }
                },
            );
            LOADING.fetch_sub(1, std::sync::atomic::Ordering::SeqCst);
            set_load_row(None);
            ui.settings(me.data());
            match outcome {
                Ok(()) => {
                    ui.status(false, "Listo");
                    ui.history("system", &format!("✓ {model} cargado: ya puedes escribir."));
                }
                Err(error) => {
                    ui.status(false, "Error");
                    ui.history(
                        "system",
                        &format!("(×ᴗ×) no se pudo cargar {model}: {error}"),
                    );
                }
            }
        });
    }

    /// A slash command from the hub or the input. False when it is not a settings command.
    pub fn command(&self, ui: &Arc<TuiUi>, input: &str) -> bool {
        let words: Vec<&str> = input.trim_start_matches('/').split_whitespace().collect();
        let arg = |i: usize| words.get(i).copied().unwrap_or_default().to_owned();
        match words.first().copied() {
            Some("provider") => match words.get(1).copied() {
                Some("add") => {
                    let mut presets: Vec<String> = vec!["(ninguno: usar una URL)".into()];
                    presets.extend(hive_agent_core::provider::presets().iter().map(|p| p.id.to_owned()));
                    ui.config_modal("provider_add", "Agregar proveedor", vec![
                        field("name", "Nombre", "nvidia", true),
                        json!({"key": "preset", "label": "Catálogo", "field_type": "select", "options": presets, "required": false}),
                        field("base_url", "URL (si no hay catálogo)", "http://127.0.0.1:11434/v1", false),
                        field("model", "Modelo", "nvidia/nemotron-3.5-super-vl-120b-a12b", true),
                        field("context_window", "Ventana de contexto (tokens)", "1000000", false),
                        json!({"key": "api_key", "label": "Clave", "secret": true, "required": false}),
                    ]);
                }
                Some("remove") => {
                    let name = arg(2);
                    self.change_config(ui, |c| c.remove(&name).map(|()| format!("Proveedor `{name}` eliminado.")));
                    let _ = self.secrets.delete(&name);
                }
                Some("set" | "use") => {
                    let name = arg(2);
                    self.change_config(ui, |c| c.use_provider(&name).map(|()| format!("Proveedor activo: {name}.")));
                }
                _ => ui.history("system", "Uso: /provider add|remove ID|set ID"),
            },
            Some("modelo" | "model") => match words.get(1).copied() {
                Some("set") => {
                    let (provider, model) = (arg(2), arg(3));
                    self.change_config(ui, |c| {
                        let p = c.providers.get_mut(&provider).ok_or(format!("no hay proveedor `{provider}`"))?;
                        p.model = Some(model.clone());
                        Ok(format!("{provider}: modelo {model}."))
                    });
                    self.load_model(ui, &provider, &model);
                }
                Some("refresh") => {
                    // Reads the provider's own list (`GET /models`) and keeps it in the config.
                    let provider = arg(2);
                    ui.history("system", &format!("Consultando los modelos de {provider}…"));
                    self.change_config(ui, |c| {
                        let (resolved, _, ids) = crate::commands::fetch_models(c, Some(&provider))
                            .map_err(|e| e.to_string())?;
                        let count = ids.len();
                        c.providers
                            .get_mut(&resolved.name)
                            .ok_or(format!("no hay proveedor `{provider}`"))?
                            .models = ids;
                        Ok(format!("{provider}: {count} modelos."))
                    });
                }
                _ => ui.history("system", "Uso: /modelo set PROVEEDOR MODELO · /modelo refresh PROVEEDOR (lee la lista del proveedor)."),
            },
            Some("mcp") => match words.get(1).copied() {
                Some("add") => ui.config_modal("mcp_add", "Agregar servidor MCP", vec![
                    field("name", "Nombre", "docs", true),
                    field("command", "Comando (servidor local)", "servidor-docs", false),
                    field("args", "Argumentos (separados por espacios)", "--raiz /proyecto", false),
                    field("url", "URL (servidor remoto)", "https://servicio.example/mcp", false),
                ]),
                Some("remove") => {
                    let name = arg(2);
                    self.change_mcp(ui, |f| f.remove(&name).map(|()| format!("Servidor MCP `{name}` eliminado.")));
                }
                Some(action @ ("enable" | "disable")) => {
                    let (name, on) = (arg(2), action == "enable");
                    self.change_mcp(ui, |f| f.set_enabled(&name, on).map(|()| format!("MCP `{name}`: {}.", if on { "activado" } else { "desactivado" })));
                }
                Some("inspect") => {
                    let name = arg(2);
                    match McpFile::load(&self.home).ok().and_then(|f| f.get(&name).cloned()) {
                        Some(server) => ui.info_modal(&format!("MCP {name}"), &serde_json::to_string_pretty(&server).unwrap_or_default()),
                        None => self.failed(ui, format!("no hay servidor MCP `{name}`")),
                    }
                }
                Some("load") => ui.settings(self.data()),
                _ => ui.history("system", "Uso: /mcp add|remove ID|enable ID|disable ID|inspect ID"),
            },
            Some("agent") => {
                let lines: Vec<String> = profiles::all()
                    .iter()
                    .map(|p| format!("{:<10} {:<12} {} herramientas", p.id, p.name, p.tools.len()))
                    .collect();
                ui.info_modal("Agentes", &format!("Los perfiles son fijos (BEE lidera y delega):\n\n{}", lines.join("\n")));
            }
            Some(unsupported @ ("skill" | "github" | "telegram")) => {
                ui.history("system", &format!("/{unsupported} no está disponible en la versión Rust."));
            }
            _ => return false,
        }
        true
    }

    /// The answer of a form this side opened.
    pub fn modal_submit(&self, ui: &TuiUi, command: &str, values: &HashMap<String, String>) {
        let get = |k: &str| {
            values
                .get(k)
                .map(|v| v.trim().to_owned())
                .filter(|v| !v.is_empty())
        };
        match command {
            "provider_add" => {
                let Some(name) = get("name") else {
                    return self.failed(ui, "falta el nombre");
                };
                let preset = get("preset").filter(|p| !p.starts_with('('));
                if let Some(id) = &preset
                    && !hive_agent_core::provider::presets()
                        .iter()
                        .any(|p| p.id == id)
                {
                    return self.failed(ui, format!("catálogo desconocido `{id}`"));
                }
                let window = match get("context_window").map(|w| w.parse::<u64>()).transpose() {
                    Ok(w) => w,
                    Err(_) => {
                        return self.failed(ui, "la ventana de contexto es un número de tokens");
                    }
                };
                let provider = ProviderConfig {
                    preset,
                    base_url: get("base_url"),
                    model: get("model"),
                    context_window: window,
                    key_env: None,
                    ..Default::default()
                };
                let key = get("api_key");
                self.change_config(ui, |c| {
                    c.add(&name, provider)?;
                    if let Some(key) = &key {
                        self.secrets.set(&name, key)?;
                    }
                    Ok(format!(
                        "Proveedor `{name}` guardado{}.",
                        if key.is_some() {
                            " con su clave"
                        } else {
                            "; falta su clave"
                        }
                    ))
                });
            }
            "mcp_add" => {
                let Some(name) = get("name") else {
                    return self.failed(ui, "falta el nombre");
                };
                match (get("command"), get("url")) {
                    (Some(command), None) => {
                        let args: Vec<String> = get("args")
                            .map(|a| a.split_whitespace().map(str::to_owned).collect())
                            .unwrap_or_default();
                        self.change_mcp(ui, |f| {
                            f.add_command(&name, &command, &args, &[])
                                .map(|()| format!("Servidor MCP `{name}` guardado."))
                        });
                    }
                    (None, Some(url)) => self.change_mcp(ui, |f| {
                        f.add_http(&name, &url, &[])
                            .map(|()| format!("Servidor MCP `{name}` guardado."))
                    }),
                    _ => self.failed(ui, "indica un comando o una URL (uno de los dos)"),
                }
            }
            _ => {}
        }
    }

    /// Choosing a provider in the hub, with the key typed there when it had none.
    pub fn provider_activate(&self, ui: &TuiUi, id: &str, api_key: Option<&str>) {
        let key = api_key
            .map(str::trim)
            .filter(|k| !k.is_empty())
            .map(str::to_owned);
        self.change_config(ui, |c| {
            c.use_provider(id)?;
            if let Some(key) = &key {
                self.secrets.set(id, key)?;
            }
            Ok(format!("Proveedor activo: {id}."))
        });
    }
}
