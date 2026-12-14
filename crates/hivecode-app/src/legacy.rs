//! What the previous (TypeScript) hivecode had configured: providers, the default one and each one's model.
//!
//! The TypeScript version kept them in its HiveDB (`<home>/data/hivedb`: collection `providers`, and
//! `codeConfig` with `default_provider` / `provider_model_<id>`) and the keys in the system keyring
//! (service `hive-code`, account `provider.<id>`; see `hivecode_config::LEGACY_SERVICE`).
//!
//! Safety: that database is **never opened in place**. It is copied (only `collections.redb` and
//! `meta.json`) to a scratch folder inside `<home>`, read there and the copy deleted, so nothing is
//! written to the old data and a running old process cannot be disturbed. Nothing else is imported
//! (history, memory, ...): only settings, into hivecode's own `config.json`. The keys are not copied
//! either: hivecode reads them from the old keyring entries when it needs them.
use hivecode_config::{Config, ProviderConfig};
use hivedb_core::{HiveDB, ScanOptions};
use serde_json::{Value, json};
use std::{
    collections::HashMap,
    path::{Path, PathBuf},
};

type Res<T> = hivecode_host::Result<T>;

#[derive(Debug, Default, PartialEq)]
pub struct Legacy {
    pub providers: Vec<(String, ProviderConfig)>,
    pub default: Option<String>,
    /// `(id, why)` for what was left out.
    pub skipped: Vec<(String, String)>,
}

fn db_dir(home: &Path) -> PathBuf {
    home.join("data").join("hivedb")
}

pub fn marker(home: &Path) -> PathBuf {
    home.join("legacy-import.json")
}

/// Whether the previous hivecode left a database here.
pub fn available(home: &Path) -> bool {
    db_dir(home).join("collections.redb").is_file()
}

/// Turns the two collections' documents into hivecode providers. `presets` are the catalog ids hivecode knows.
pub fn build(providers: &[Value], config: &[Value], presets: &[&str]) -> Legacy {
    let setting: HashMap<&str, &str> = config
        .iter()
        .filter_map(|d| Some((d["key"].as_str()?, d["value"].as_str()?)))
        .collect();
    let mut docs: Vec<&Value> = providers.iter().collect();
    docs.sort_by_key(|d| d["id"].as_str().unwrap_or_default().to_owned());
    let mut out = Legacy::default();
    for doc in docs {
        let Some(id) = doc["id"].as_str() else {
            continue;
        };
        // The previous version also listed speech providers (ElevenLabs, Piper): not language models.
        if doc["category"].as_str().is_some_and(|c| c != "llm") {
            continue;
        }
        let skip = |out: &mut Legacy, why: &str| out.skipped.push((id.to_owned(), why.to_owned()));
        if doc["enabled"] == false {
            skip(&mut out, "desactivado");
            continue;
        }
        if id == "codex" {
            skip(&mut out, "usa el login de ChatGPT, que no se admite");
            continue;
        }
        let Some(model) = setting
            .get(format!("provider_model_{id}").as_str())
            .filter(|m| !m.is_empty())
        else {
            skip(&mut out, "sin modelo configurado");
            continue;
        };
        let known = presets.contains(&id);
        let base_url = doc["base_url"].as_str().filter(|u| !u.is_empty());
        if !known && base_url.is_none() {
            skip(&mut out, "ni catálogo ni URL");
            continue;
        }
        out.providers.push((
            id.to_owned(),
            ProviderConfig {
                preset: known.then(|| id.to_owned()),
                base_url: (!known).then(|| base_url.map(str::to_owned)).flatten(),
                model: Some((*model).to_owned()),
                context_window: None,
                key_env: None,
                ..Default::default()
            },
        ));
    }
    let imported = |name: &str| out.providers.iter().any(|(n, _)| n == name);
    out.default = setting
        .get("default_provider")
        .filter(|d| imported(d))
        .map(|d| (*d).to_owned())
        .or_else(|| {
            providers
                .iter()
                .filter(|d| d["active"] == true)
                .filter_map(|d| d["id"].as_str())
                .find(|id| imported(id))
                .map(str::to_owned)
        });
    out
}

/// Reads the previous configuration from a copy of its database.
pub fn read(home: &Path) -> Res<Legacy> {
    let source = db_dir(home);
    let scratch = tempfile::Builder::new()
        .prefix(".legacy-import-")
        .tempdir_in(home)?;
    let copy = scratch.path().join("hivedb");
    std::fs::create_dir_all(&copy)?;
    std::fs::copy(
        source.join("collections.redb"),
        copy.join("collections.redb"),
    )?;
    if source.join("meta.json").is_file() {
        std::fs::copy(source.join("meta.json"), copy.join("meta.json"))?;
    }
    let db = HiveDB::open(&copy).map_err(|e| format!("no pude leer la base anterior: {e}"))?;
    let scan = |collection: &str| -> Vec<Value> {
        db.col_scan(
            collection,
            &ScanOptions {
                limit: 1000,
                ..Default::default()
            },
        )
        .unwrap_or_default()
        .into_iter()
        .map(|entry| entry.doc)
        .collect()
    };
    let (providers, config) = (scan("providers"), scan("codeConfig"));
    let presets: Vec<&str> = hive_agent_core::provider::presets()
        .iter()
        .map(|p| p.id)
        .collect();
    drop(db);
    Ok(build(&providers, &config, &presets))
}

/// The model catalog of the previous version's database: one document per model, with its provider,
/// context window and output limit. Read from a copy, like the providers.
fn read_models(home: &Path) -> Res<Vec<Value>> {
    let source = db_dir(home);
    let scratch = tempfile::Builder::new()
        .prefix(".legacy-models-")
        .tempdir_in(home)?;
    let copy = scratch.path().join("hivedb");
    std::fs::create_dir_all(&copy)?;
    std::fs::copy(
        source.join("collections.redb"),
        copy.join("collections.redb"),
    )?;
    if source.join("meta.json").is_file() {
        std::fs::copy(source.join("meta.json"), copy.join("meta.json"))?;
    }
    let db = HiveDB::open(&copy).map_err(|e| format!("no pude leer la base anterior: {e}"))?;
    let docs = db
        .col_scan(
            "models",
            &ScanOptions {
                limit: 100_000,
                ..Default::default()
            },
        )
        .unwrap_or_default()
        .into_iter()
        .map(|entry| entry.doc)
        .collect();
    drop(db);
    Ok(docs)
}

/// Looks up the limits of `model` among the catalog's documents: same provider, and the model's id or
/// its wire name. A model the catalog does not know, or lists with no window, has none.
pub fn limits_of(
    docs: &[Value],
    provider: &str,
    model: &str,
) -> Option<hivecode_config::ModelLimits> {
    let doc = docs.iter().find(|d| {
        d["provider_id"] == provider && (d["id"] == model || d["catalog_wire_id"] == model)
    })?;
    let window = doc["context_window"].as_u64().filter(|w| *w > 0);
    let output = doc["max_output_tokens"].as_u64().filter(|w| *w > 0);
    (window.is_some() || output.is_some()).then_some(hivecode_config::ModelLimits {
        context_window: window,
        max_output_tokens: output,
    })
}

/// Fills `limits` of every configured provider from the catalog, for the models it lists and the
/// current one. Returns how many models got limits.
pub fn sync_limits(home: &Path) -> Res<usize> {
    let docs = read_models(home)?;
    let mut config = Config::load(home)?;
    let mut found = 0;
    for (name, provider) in config.providers.iter_mut() {
        let models: Vec<String> = provider
            .models
            .iter()
            .cloned()
            .chain(provider.model.clone())
            .collect();
        for model in models {
            if let Some(limits) = limits_of(&docs, name, &model)
                && provider.limits.insert(model, limits) != Some(limits)
            {
                found += 1;
            }
        }
    }
    config.save(home)?;
    Ok(found)
}

/// Imports into `config.json`. A provider already there is kept unless `replace`. Records the outcome in
/// `legacy-import.json` so the (large) copy is not repeated on every start.
pub fn run(home: &Path, replace: bool) -> Res<Legacy> {
    let outcome = read(home).and_then(|legacy| {
        let mut config = Config::load(home)?;
        let had_active = config.active.is_some();
        for (name, provider) in &legacy.providers {
            if replace || !config.providers.contains_key(name) {
                config.add(name, provider.clone())?;
            }
        }
        if let Some(default) = &legacy.default
            && (replace || !had_active)
        {
            config.use_provider(default)?;
        }
        config.save(home)?;
        Ok(legacy)
    });
    let record = match &outcome {
        Ok(l) => {
            json!({"imported": l.providers.iter().map(|(n, _)| n).collect::<Vec<_>>(), "default": l.default,
                        "skipped": l.skipped, "source": db_dir(home)})
        }
        Err(e) => json!({"error": e.to_string(), "source": db_dir(home)}),
    };
    let _ = std::fs::write(
        marker(home),
        serde_json::to_string_pretty(&record).unwrap_or_default(),
    );
    outcome
}

/// First start with the previous hivecode's data and no `config.json` of ours: import once.
pub fn auto(home: &Path) -> Option<Res<Legacy>> {
    (available(home) && !Config::path(home).exists() && !marker(home).exists())
        .then(|| run(home, false))
}

/// A short account of an import, for a terminal or the TUI.
pub fn describe(legacy: &Legacy) -> String {
    if legacy.providers.is_empty() {
        return "No encontré proveedores con modelo en la configuración de la versión anterior."
            .into();
    }
    let names: Vec<&str> = legacy.providers.iter().map(|(n, _)| n.as_str()).collect();
    let mut text = format!(
        "Importé la configuración de la versión anterior: {} (activo: {}). Las claves se leen del llavero donde ya estaban.",
        names.join(", "),
        legacy.default.as_deref().unwrap_or("—")
    );
    let notable: Vec<String> = legacy
        .skipped
        .iter()
        .filter(|(_, why)| !why.starts_with("sin modelo"))
        .map(|(id, why)| format!("{id} ({why})"))
        .collect();
    if !notable.is_empty() {
        text.push_str(&format!(" Sin importar: {}.", notable.join(", ")));
    }
    text
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_model_gets_the_window_and_output_limit_the_catalog_lists_for_it() {
        let docs = vec![
            json!({"id": "gemini-3.8-flash", "provider_id": "gemini",
                   "context_window": 1048576, "max_output_tokens": 65536}),
            json!({"id": "~x/y", "catalog_wire_id": "x/y", "provider_id": "openrouter",
                   "context_window": 0}),
            json!({"id": "gemini-3.8-flash", "provider_id": "openrouter",
                   "context_window": 5, "max_output_tokens": 5}),
        ];
        let found = limits_of(&docs, "gemini", "gemini-3.8-flash").unwrap();
        assert_eq!(found.context_window, Some(1_048_576));
        assert_eq!(found.max_output_tokens, Some(65_536));
        assert_eq!(
            limits_of(&docs, "openrouter", "x/y"),
            None,
            "a zero window is no data"
        );
        assert_eq!(limits_of(&docs, "gemini", "other"), None);
    }

    fn provider(id: &str, category: &str, enabled: bool, active: bool, url: Option<&str>) -> Value {
        json!({"id": id, "category": category, "enabled": enabled, "active": active, "base_url": url})
    }
    fn setting(key: &str, value: &str) -> Value {
        json!({"key": key, "value": value})
    }
    const PRESETS: &[&str] = &["deepseek", "gemini", "openrouter"];

    #[test]
    fn only_language_model_providers_with_a_model_are_imported_with_their_default() {
        let providers = vec![
            provider(
                "deepseek",
                "llm",
                true,
                true,
                Some("https://api.deepseek.com/v1"),
            ),
            provider("gemini", "llm", true, true, None),
            provider(
                "groq",
                "llm",
                true,
                false,
                Some("https://api.groq.com/openai/v1"),
            ), // no model
            provider(
                "codex",
                "llm",
                true,
                false,
                Some("https://api.openai.com/v1"),
            ),
            provider("elevenlabs", "tts", true, false, None),
            provider(
                "mi-local",
                "llm",
                true,
                false,
                Some("http://127.0.0.1:11434/v1"),
            ),
            provider("sin-url", "llm", true, false, None),
            provider("apagado", "llm", false, false, None),
        ];
        let config = vec![
            setting("default_provider", "deepseek"),
            setting("provider_model_deepseek", "deepseek-flash"),
            setting("provider_model_gemini", "gemini-3.8-flash"),
            setting("provider_model_codex", "gpt-5"),
            setting("provider_model_mi-local", "llama3"),
            setting("provider_model_sin-url", "x"),
            setting("provider_catalog.deepseek", "{}"),
        ];
        let legacy = build(&providers, &config, PRESETS);
        let names: Vec<&str> = legacy.providers.iter().map(|(n, _)| n.as_str()).collect();
        assert_eq!(names, vec!["deepseek", "gemini", "mi-local"]);
        let deepseek = &legacy.providers[0].1;
        assert_eq!(
            (
                deepseek.preset.as_deref(),
                deepseek.base_url.as_deref(),
                deepseek.model.as_deref()
            ),
            (Some("deepseek"), None, Some("deepseek-flash"))
        );
        let local = &legacy.providers[2].1;
        assert_eq!(
            (local.preset.as_deref(), local.base_url.as_deref()),
            (None, Some("http://127.0.0.1:11434/v1")),
            "an unknown provider keeps its URL"
        );
        assert_eq!(legacy.default.as_deref(), Some("deepseek"));
        let why = |id: &str| {
            legacy
                .skipped
                .iter()
                .find(|(i, _)| i == id)
                .map(|(_, w)| w.as_str())
        };
        assert_eq!(why("groq"), Some("sin modelo configurado"));
        assert!(why("codex").unwrap().contains("ChatGPT"));
        assert_eq!(why("sin-url"), Some("ni catálogo ni URL"));
        assert_eq!(why("apagado"), Some("desactivado"));
        assert_eq!(
            why("elevenlabs"),
            None,
            "speech providers are not mentioned"
        );
    }

    #[test]
    fn the_default_falls_back_to_an_active_imported_provider_and_is_never_one_that_was_left_out() {
        let providers = vec![
            provider("gemini", "llm", true, true, None),
            provider("deepseek", "llm", true, false, None),
        ];
        let config = vec![
            setting("default_provider", "codex"),
            setting("provider_model_gemini", "g"),
            setting("provider_model_deepseek", "d"),
        ];
        assert_eq!(
            build(&providers, &config, PRESETS).default.as_deref(),
            Some("gemini")
        );
        assert_eq!(build(&[], &[], PRESETS), Legacy::default());
    }

    #[test]
    fn the_description_names_what_came_in_and_what_did_not_without_noise_about_unconfigured_ones() {
        let legacy = Legacy {
            providers: vec![("deepseek".into(), ProviderConfig::default())],
            default: Some("deepseek".into()),
            skipped: vec![
                ("groq".into(), "sin modelo configurado".into()),
                (
                    "codex".into(),
                    "usa el login de ChatGPT, que no se admite".into(),
                ),
            ],
        };
        let text = describe(&legacy);
        assert!(
            text.contains("deepseek (activo: deepseek)") || text.contains("deepseek"),
            "{text}"
        );
        assert!(text.contains("codex") && !text.contains("groq"), "{text}");
    }
}
