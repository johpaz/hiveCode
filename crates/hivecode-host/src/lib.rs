//! Agent-loop host for hivecode.
//!
//! The SDK engine is sans-I/O: it says what to do next (call the model, run a tool, finish) and
//! the host does it. This crate is that host for hivecode. It owns the durable session, the
//! provider and the sandboxed tools, and drives one turn at a time, reporting progress through a
//! callback so a terminal UI, a headless NDJSON stream or a test can all render it.
pub use hive_agent_core::provider::CancellationToken;
use hive_agent_core::{
    Action, Tool,
    durable_handle::DurableEngineHandle,
    provider::{ModelEvent, NativeProvider},
    sessions::SessionStore,
    tools::NativeTools,
};
use serde_json::{Value, json};
use std::{
    path::PathBuf,
    sync::{Arc, Mutex},
};

pub type Error = Box<dyn std::error::Error + Send + Sync>;
pub type Result<T> = std::result::Result<T, Error>;

const DEFAULT_COMMAND_TIMEOUT_MS: u64 = 180_000;
const MAX_COMMAND_TIMEOUT_MS: u64 = 600_000;

/// Execution mode (docs/modes.md). `plan` investigates and never writes, `approval` asks before each
/// mutating tool, `auto` runs everything.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Mode {
    #[default]
    Plan,
    Approval,
    Auto,
}
impl Mode {
    pub fn parse(text: &str) -> Option<Self> {
        match text.trim() {
            "plan" => Some(Self::Plan),
            "approval" => Some(Self::Approval),
            "auto" => Some(Self::Auto),
            _ => None,
        }
    }
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Plan => "plan",
            Self::Approval => "approval",
            Self::Auto => "auto",
        }
    }
}

/// Tools that change the project or the machine. Everything else only reads.
pub fn mutates(tool: &str) -> bool {
    !matches!(
        tool,
        "fs_read" | "fs_list" | "fs_glob" | "fs_grep" | "web_fetch" | "web_search"
    )
}

/// A session store several hosts can share (the lead and its workers use one).
pub type Store = Arc<Mutex<Option<SessionStore>>>;

/// Opens the HiveDB session store at `path`. Open it once per process and share it.
pub fn open_store(path: &std::path::Path) -> Result<Store> {
    Ok(Arc::new(Mutex::new(Some(SessionStore::open(
        path,
        "hivecode".to_owned(),
    )?))))
}

pub type BoxFuture<'a, T> = std::pin::Pin<Box<dyn std::future::Future<Output = T> + Send + 'a>>;

/// Tools the host offers besides the SDK's own (`fs_*`, `command_run`, ...). The host advertises
/// their definitions, asks `mutates` before running one (the mode decides), and runs them.
pub trait ToolSet: Send + Sync {
    fn definitions(&self) -> Vec<Tool>;
    /// Whether this call changes anything (it may depend on the arguments, e.g. `git_branch`).
    fn mutates(&self, name: &str, arguments: &Value) -> bool;
    fn execute<'a>(
        &'a self,
        name: &'a str,
        arguments: Value,
        cancel: &'a CancellationToken,
    ) -> BoxFuture<'a, Result<Value>>;
}

/// The shared budget an agent draws from: an SDK objective in the store, and the agent's depth in it
/// (0 for the lead, 1 for workers).
#[derive(Debug, Clone)]
pub struct Budget {
    pub objective_id: String,
    pub depth: u32,
}

/// Limits for a whole run (the lead and every worker together). The SDK defaults (8 model calls, 16
/// tool calls) are made for a chat turn, not for code work, so hivecode sets its own.
#[derive(Debug, Clone, PartialEq)]
pub struct BudgetLimits {
    pub max_model_calls: u32,
    pub max_tool_calls: u32,
    /// Output tokens one model call may use.
    pub max_output_tokens: u64,
    /// Output tokens for the whole run.
    pub max_total_output_tokens: u64,
    /// Wall-clock limit for the whole run, in milliseconds.
    pub max_run_ms: Option<u64>,
}
impl Default for BudgetLimits {
    fn default() -> Self {
        Self {
            max_model_calls: 400,
            max_tool_calls: 2000,
            max_output_tokens: 32_768,
            max_total_output_tokens: 1_000_000,
            max_run_ms: None,
        }
    }
}

/// Opens (or reopens) the root budget `id` in the store and returns its snapshot.
pub fn open_budget(store: &Store, id: &str, limits: &BudgetLimits) -> Result<Value> {
    let policy = serde_json::from_value(json!({
        "max_model_calls": limits.max_model_calls,
        "max_tool_calls": limits.max_tool_calls,
        "max_depth": 2,
        "max_output_tokens": limits.max_output_tokens,
        "max_total_output_tokens": limits.max_total_output_tokens,
        "max_run_ms": limits.max_run_ms,
    }))?;
    let guard = store.lock().map_err(|_| "store lock poisoned")?;
    let store = guard.as_ref().ok_or("the store is closed")?;
    Ok(store.open_objective(id, policy)?)
}

/// Abandons an unfinished turn of a session (the SDK's explicit recovery): the conversation goes back to
/// what was committed before the turn, and the abandoned turn stays on record. Returns whether there
/// was anything to abandon. It does not undo effects of the tools the turn already ran, and the
/// original process must have stopped.
pub fn discard_unfinished(store: &Store, agent: &str, session: &str) -> Result<bool> {
    let guard = store.lock().map_err(|_| "store lock poisoned")?;
    let store = guard.as_ref().ok_or("the store is closed")?;
    match store.recover(agent, session) {
        Ok(_) => Ok(true),
        Err(e) => {
            let text = e.to_string();
            // Nothing to recover: the session is not mid-turn, or it never existed.
            if text.contains("does not need recovery") || text.contains("does not exist") {
                Ok(false)
            } else {
                Err(e.into())
            }
        }
    }
}

/// What the run has used so far (the SDK's own snapshot: calls granted, tokens, whether it stopped).
pub fn budget_snapshot(store: &Store, id: &str) -> Result<Value> {
    let guard = store.lock().map_err(|_| "store lock poisoned")?;
    let store = guard.as_ref().ok_or("the store is closed")?;
    Ok(store.inspect_objective(id)?)
}

/// Everything needed to open one agent session.
#[derive(Clone)]
pub struct HostConfig {
    /// HiveDB directory holding sessions and checkpoints.
    pub db: PathBuf,
    /// Project directory the file and command tools are confined to.
    pub root: PathBuf,
    /// Native provider config (`kind`, `base_url`, `api_key`, ... or a `preset`).
    pub provider: Value,
    pub model: String,
    pub system: Option<String>,
    pub agent: String,
    pub session: String,
    pub max_turns: u32,
    /// Programs the agent may run (exact names, no shell). Empty disables `command_run`.
    pub allowed_programs: Vec<String>,
    pub mode: Mode,
    /// The model's context window in tokens. When known, the SDK keeps each request inside it by
    /// dropping the oldest whole turns (nothing is summarised by a model, nothing is deleted from
    /// the stored history). Unknown means no limit is enforced.
    pub context_window: Option<u64>,
    /// Tool calls allowed in one turn (`HIVECODE_AGENT_MAX_STEPS` in the TS version).
    pub max_tool_calls: u32,
    /// The SDK's web policy (`web_fetch`, and `web_search` when a search backend is given), e.g.
    /// `{"search": {"kind": "brave", "api_key": "..."}}`. None leaves the web tools out. By default
    /// only public hosts are reachable; `allow_private_hosts` opens loopback and the LAN.
    pub web: Option<Value>,
    /// Share an already open store instead of opening `db`.
    pub store: Option<Store>,
    /// Draw from a shared budget (see [`open_budget`]). None leaves only the agent's own limits.
    pub budget: Option<Budget>,
    /// When set, only these tool names are offered (a profile's allowlist). The engine rejects any
    /// call to a tool it was not given, so this is also what is enforced.
    pub allowed_tools: Option<Vec<String>>,
    /// Extra tool sets, after the SDK's own.
    pub extra_tools: Vec<Arc<dyn ToolSet>>,
}

/// Tokens reserved in the input budget for each attachment (an image is counted, not tokenized).
const ATTACHMENT_TOKENS: u64 = 2048;

/// Times the same call may return the same result before the turn is stopped as a loop.
const MAX_IDENTICAL_RESULTS: u32 = 6;

/// Share of the window the request may fill; the rest is for the answer.
const INPUT_SHARE_PERCENT: u64 = 80;

/// The SDK loop policy for these settings.
pub fn loop_policy(window: Option<u64>, max_tool_calls: u32) -> Value {
    // The SDK stops a turn when the same call returns the same result twice. An agent that checks
    // the tree between changes meets that by itself, so a real loop is told apart by more repeats.
    let mut policy = json!({
        "max_tool_calls": max_tool_calls,
        "max_identical_tool_results": MAX_IDENTICAL_RESULTS,
    });
    if let Some(window) = window {
        policy["input_token_budget"] = json!({
            // Neutral: the estimate is checked against the provider's protocol, and a Gemini or
            // Anthropic provider rejects a count framed as OpenAI chat JSON.
            "encoding": "o200k_base",
            "framing": "neutral_json",
            "max_tokens": window * INPUT_SHARE_PERCENT / 100,
            // The SDK refuses a turn with attachments unless it knows what to reserve for each.
            "attachment_tokens": ATTACHMENT_TOKENS,
        });
        policy["context_overflow"] = json!("drop_oldest_turns");
    }
    policy
}

/// Model turns one agent may take in a run (`HIVECODE_AGENT_MAX_TURNS`). A multi-file task takes far
/// more than the 24 it used to be capped at; the shared budget and `HIVECODE_AGENT_MAX_STEPS` are the
/// limits that matter, and this one only keeps a loop from running forever.
pub fn max_turns() -> u32 {
    std::env::var("HIVECODE_AGENT_MAX_TURNS")
        .ok()
        .and_then(|v| v.parse().ok())
        .filter(|&n| n > 0)
        .unwrap_or(200)
}

/// Share of a limit from which the note tells the model it is close.
const NEAR_LIMIT_PERCENT: u64 = 80;

/// One line telling the model what it has used of the shared budget and how long the turn has run.
/// It is information, not a new cap: the limits are the ones already in force. When a limit is near,
/// it says so, so the model can wrap up instead of being cut off mid-work.
pub fn resource_note(snapshot: &Value, elapsed: std::time::Duration) -> String {
    let policy = &snapshot["policy"];
    let mut parts = vec![format!(
        "{} min transcurridos en este turno",
        elapsed.as_secs() / 60
    )];
    let mut near = vec![];
    for (label, used, max) in [
        ("llamadas al modelo", "model_calls", "max_model_calls"),
        ("llamadas a herramientas", "tool_calls", "max_tool_calls"),
        (
            "tokens de salida",
            "output_tokens",
            "max_total_output_tokens",
        ),
    ] {
        let (Some(used), Some(max)) = (snapshot[used].as_u64(), policy[max].as_u64()) else {
            continue;
        };
        parts.push(format!("{label} {used}/{max}"));
        if max > 0 && used * 100 / max >= NEAR_LIMIT_PERCENT {
            near.push(label);
        }
    }
    if let (Some(deadline), Some(max_ms)) = (
        snapshot["deadline_unix_ms"].as_u64(),
        policy["max_run_ms"].as_u64(),
    ) {
        let now = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map_or(0, |d| d.as_millis() as u64);
        let left = deadline.saturating_sub(now);
        parts.push(format!(
            "quedan {} min de {}",
            left / 60_000,
            max_ms / 60_000
        ));
        if left * 100 / max_ms.max(1) <= 100 - NEAR_LIMIT_PERCENT {
            near.push("tiempo");
        }
    }
    let mut note = format!("[Recursos de la corrida: {}.", parts.join(" · "));
    if !near.is_empty() {
        note.push_str(&format!(
            " Cerca del límite de {}: cierra con lo que tienes y deja claro qué falta.",
            near.join(", ")
        ));
    }
    note.push(']');
    note
}

/// Adds the note to the last message of a request (the prompt or the last tool result) without a new
/// role, which every provider accepts. The stored conversation is not touched.
fn append_resource_note(request: &mut hive_agent_core::ModelRequest, note: &str) {
    if let Some(last) = request.messages.last_mut()
        && (last.role == "user" || last.role == "tool")
        && let Some(content) = &mut last.content
    {
        content.push_str("\n\n");
        content.push_str(note);
    }
}

/// Progress of a turn, in the order it happens.
#[derive(Debug, Clone, PartialEq)]
pub enum Event {
    Text(String),
    ToolStart {
        name: String,
        arguments: Value,
    },
    ToolDone {
        name: String,
        ok: bool,
    },
    /// A tool was not run (blocked by the mode or declined by the person).
    ToolDenied {
        name: String,
        reason: String,
    },
    /// The provider is not ready yet and the host is waiting to ask again.
    Waiting {
        message: String,
    },
    /// The size of the request the model just answered, in tokens: what the provider counted, or an
    /// estimate (one token per four bytes) when it reported nothing.
    Context {
        tokens: u64,
        estimated: bool,
        window: Option<u64>,
    },
}

/// How long the host keeps asking a provider that says it is not ready (a model being loaded).
const MAX_LOADING_WAIT: std::time::Duration = std::time::Duration::from_secs(600);

/// Whether a provider error is the server saying "not ready": a gateway or loading status, or a
/// HiveAgents backend refusing a load because another lease holds it (409 on `/api/load`; the lease
/// expires by itself).
fn is_loading(error: &str) -> bool {
    ["502", "503", "504"]
        .iter()
        .any(|code| error.contains(code))
        || error.contains("/api/load returned HTTP 409")
}

pub struct Host {
    handle: Arc<DurableEngineHandle>,
    provider: NativeProvider,
    tools: NativeTools,
    native_command: bool,
    extra: Vec<Arc<dyn ToolSet>>,
    mode: Mutex<Mode>,
    budget: Option<Budget>,
    store: Store,
    /// Attachments (images) for the next turn: the first `run` takes them.
    attachments: Mutex<Vec<Value>>,
    context_window: Option<u64>,
}

impl Host {
    pub fn open(config: HostConfig) -> Result<Self> {
        let mut tools_config = json!({"root": config.root});
        let mut native_command = !config.allowed_programs.is_empty();
        if native_command {
            tools_config["command"] = json!({
                "allowed_programs": config.allowed_programs,
                "max_timeout_ms": MAX_COMMAND_TIMEOUT_MS,
            });
        }
        if let Some(web) = &config.web {
            tools_config["web"] = web.clone();
        }
        let tools = NativeTools::from_json(tools_config)?;
        let provider = NativeProvider::from_json(&config.provider.to_string())?;
        let mut definitions = tools.tool_definitions();
        for set in &config.extra_tools {
            let extra_definitions = set.definitions();
            native_command &= !extra_definitions
                .iter()
                .any(|tool| tool.name == "command_run");
            definitions.extend(extra_definitions);
        }
        if let Some(allowed) = &config.allowed_tools {
            definitions.retain(|tool| allowed.contains(&tool.name));
        }
        let store = match config.store {
            Some(store) => store,
            None => open_store(&config.db)?,
        };
        let engine = json!({
            "op": "create",
            "model": config.model,
            "system": config.system,
            "tools": definitions,
            "max_turns": config.max_turns,
            "policy": loop_policy(config.context_window, config.max_tool_calls),
        });
        let handle = DurableEngineHandle::open(
            store.clone(),
            config.agent,
            config.session,
            &engine.to_string(),
            false,
        )?;
        Ok(Self {
            handle: Arc::new(handle),
            provider,
            tools,
            native_command,
            extra: config.extra_tools,
            mode: Mutex::new(config.mode),
            budget: config.budget,
            store,
            attachments: Mutex::default(),
            context_window: config.context_window,
        })
    }

    /// Attaches media to the next turn: each item is `{"kind": "image", "media_type": "image/png",
    /// "data": "<base64>"}`. The next `run` sends them with its prompt and forgets them, so a turn that
    /// repeats (repair cycles) does not send the same images again.
    pub fn attach(&self, items: Vec<Value>) {
        self.attachments
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .extend(items);
    }

    /// The whole stored conversation, including turns the context window leaves out of requests.
    pub async fn messages(&self) -> Result<Vec<Value>> {
        let all = self.dispatch(json!({"op": "messages"})).await?;
        Ok(all.as_array().cloned().unwrap_or_default())
    }

    pub fn mode(&self) -> Mode {
        *self.mode.lock().unwrap_or_else(|e| e.into_inner())
    }
    /// Takes effect on the next tool call, including inside a turn that is already running.
    pub fn set_mode(&self, mode: Mode) {
        *self.mode.lock().unwrap_or_else(|e| e.into_inner()) = mode;
    }

    async fn dispatch(&self, command: Value) -> Result<Value> {
        let handle = self.handle.clone();
        let reply =
            tokio::task::spawn_blocking(move || handle.dispatch(&command.to_string())).await??;
        Ok(serde_json::from_str(&reply)?)
    }

    /// Run one user turn to completion and return the final answer.
    pub async fn run(
        &self,
        prompt: &str,
        on_event: &mut (dyn FnMut(Event) + Send),
        approve: &mut (dyn FnMut(&str, &Value) -> bool + Send),
        cancel: &CancellationToken,
    ) -> Result<String> {
        let started = std::time::Instant::now();
        let attachments =
            std::mem::take(&mut *self.attachments.lock().unwrap_or_else(|e| e.into_inner()));
        let prompt_value = if attachments.is_empty() {
            json!(prompt)
        } else {
            json!({"text": prompt, "attachments": attachments})
        };
        let mut begin = json!({"op": "begin_run", "prompt": prompt_value});
        if let Some(budget) = &self.budget {
            begin["objective_id"] = json!(budget.objective_id);
            begin["objective_depth"] = json!(budget.depth);
        }
        let mut frame = self.dispatch(begin).await?;
        loop {
            let action: Action = serde_json::from_value(frame["action"].clone())?;
            match action {
                Action::Model { .. } => {
                    if cancel.is_cancelled() {
                        return Err("turn cancelled".into());
                    }
                    frame = self.dispatch(json!({"op": "claim"})).await?;
                    let Action::Model { mut request } =
                        serde_json::from_value(frame["action"].clone())?
                    else {
                        continue;
                    };
                    let execution_id = execution_id(&frame)?;
                    // The durable engine compares tool definitions when reopening sessions.
                    // Publish the host's runtime limits on the provider request.
                    if self.native_command
                        && let Some(tool) = request
                            .tools
                            .iter_mut()
                            .find(|tool| tool.name == "command_run")
                    {
                        tool.description.push_str(&format!(
                            " Timeout in milliseconds: defaults to {DEFAULT_COMMAND_TIMEOUT_MS}, maximum {MAX_COMMAND_TIMEOUT_MS}."
                        ));
                        let timeout = &mut tool.parameters["properties"]["timeout_ms"];
                        timeout["default"] = json!(DEFAULT_COMMAND_TIMEOUT_MS);
                        timeout["maximum"] = json!(MAX_COMMAND_TIMEOUT_MS);
                    }
                    if let Some(budget) = &self.budget
                        && let Ok(snapshot) = budget_snapshot(&self.store, &budget.objective_id)
                    {
                        append_resource_note(
                            &mut request,
                            &resource_note(&snapshot, started.elapsed()),
                        );
                    }
                    // A local server that loads models on demand answers 5xx while it loads the one
                    // asked for. Wait and ask again instead of failing the turn; only when nothing
                    // has streamed yet, so no text is ever repeated.
                    let mut waited = std::time::Duration::ZERO;
                    let mut delay = std::time::Duration::from_secs(3);
                    let reply = 'call: loop {
                        let stream = self.provider.start(request.clone(), true);
                        let mut streamed = false;
                        let failure = loop {
                            let event = tokio::select! {
                                biased;
                                _ = cancel.cancelled() => {
                                    stream.cancel();
                                    return Err("turn cancelled; the model call stays pending".into());
                                }
                                event = stream.next() => event,
                            };
                            match event {
                                Ok(Some(ModelEvent::TextDelta { text })) => {
                                    streamed = true;
                                    on_event(Event::Text(text));
                                }
                                Ok(Some(ModelEvent::Reply { reply })) => break 'call reply,
                                Ok(Some(_)) => {}
                                Ok(None) => {
                                    return Err("the provider closed without a final reply".into());
                                }
                                Err(error) => break error,
                            }
                        };
                        if streamed
                            || !is_loading(&failure.to_string())
                            || waited >= MAX_LOADING_WAIT
                        {
                            return Err(failure.into());
                        }
                        on_event(Event::Waiting {
                            message: format!(
                                "el proveedor no está listo (cargando el modelo u ocupado); reintento en {} s",
                                delay.as_secs()
                            ),
                        });
                        tokio::select! {
                            biased;
                            _ = cancel.cancelled() => return Err("turn cancelled".into()),
                            _ = tokio::time::sleep(delay) => {}
                        }
                        waited += delay;
                        delay = (delay * 2).min(std::time::Duration::from_secs(30));
                    };
                    let (tokens, estimated) = match reply.usage.as_ref().map(|u| u.input_tokens) {
                        Some(n) if n > 0 => (n, false),
                        _ => (
                            serde_json::to_string(&request).map_or(0, |s| s.len() as u64 / 4),
                            true,
                        ),
                    };
                    on_event(Event::Context {
                        tokens,
                        estimated,
                        window: self.context_window,
                    });
                    frame = self
                        .dispatch(json!({"op": "advance", "execution_id": execution_id,
                            "outcome": {"type": "model", "reply": reply}}))
                        .await?;
                }
                Action::Tool { call } => {
                    if cancel.is_cancelled() {
                        return Err("turn cancelled before the tool ran".into());
                    }
                    frame = self.dispatch(json!({"op": "claim"})).await?;
                    let execution_id = execution_id(&frame)?;
                    let extra = self
                        .extra
                        .iter()
                        .find(|set| set.definitions().iter().any(|t| t.name == call.name));
                    let mut arguments = call.arguments;
                    if extra.is_none()
                        && let Some(fields) = arguments.as_object_mut()
                    {
                        match call.name.as_str() {
                            "fs_write" => {
                                fields.entry("create_dirs").or_insert(Value::Bool(true));
                            }
                            "command_run" => {
                                fields
                                    .entry("timeout_ms")
                                    .or_insert(json!(DEFAULT_COMMAND_TIMEOUT_MS));
                            }
                            _ => {}
                        }
                    }
                    on_event(Event::ToolStart {
                        name: call.name.clone(),
                        arguments: arguments.clone(),
                    });
                    let changes = match extra {
                        Some(set) => set.mutates(&call.name, &arguments),
                        None => mutates(&call.name),
                    };
                    let denied = if !changes {
                        None
                    } else {
                        match self.mode() {
                            Mode::Auto => None,
                            Mode::Plan => Some(
                                "plan mode does not allow changes; describe the change in your plan instead",
                            ),
                            Mode::Approval => (!approve(&call.name, &arguments))
                                .then_some("the person declined this tool call"),
                        }
                    };
                    let result = if let Some(reason) = denied {
                        on_event(Event::ToolDenied {
                            name: call.name.clone(),
                            reason: reason.into(),
                        });
                        json!({"ok": false, "error": reason})
                    } else {
                        let outcome = match extra {
                            Some(set) => set.execute(&call.name, arguments, cancel).await,
                            None => self
                                .tools
                                .execute_tool(&call.name, arguments, cancel)
                                .await
                                .map_err(Into::into),
                        };
                        let result = match outcome {
                            Ok(value) => value,
                            Err(error) => json!({"ok": false, "error": error.to_string()}),
                        };
                        let ok = result["ok"] != false
                            && (extra.is_some()
                                || call.name != "command_run"
                                || (result["exit_code"].as_i64() == Some(0)
                                    && result["timed_out"].as_bool() == Some(false)));
                        on_event(Event::ToolDone {
                            name: call.name.clone(),
                            ok,
                        });
                        result
                    };
                    frame = self
                        .dispatch(json!({"op": "advance", "execution_id": execution_id,
                            "outcome": {"type": "tool", "result": result}}))
                        .await?;
                }
                Action::ToolRejected { .. } => {
                    frame = self.dispatch(json!({"op": "reject"})).await?;
                }
                Action::Complete { content, .. } => {
                    self.dispatch(json!({"op": "commit"})).await?;
                    return Ok(content);
                }
                Action::Stopped { reason, .. } => {
                    self.dispatch(json!({"op": "commit"})).await?;
                    return Err(format!("the SDK stopped the turn: {reason:?}").into());
                }
                Action::Idle => return Err("the SDK did not start the turn".into()),
            }
        }
    }
}

fn execution_id(frame: &Value) -> Result<String> {
    frame["operation"]["execution_id"]
        .as_str()
        .map(str::to_owned)
        .ok_or_else(|| "the frame carries no execution id".into())
}

#[cfg(test)]
mod tests {
    use super::is_loading;

    #[test]
    fn the_input_budget_is_framed_neutrally_so_any_provider_protocol_accepts_it() {
        let policy = super::loop_policy(Some(1_000_000), 10);
        assert_eq!(policy["input_token_budget"]["framing"], "neutral_json");
        assert_eq!(policy["input_token_budget"]["max_tokens"], 800_000);
        assert!(
            super::loop_policy(None, 10)
                .get("input_token_budget")
                .is_none()
        );
    }

    #[test]
    fn only_not_ready_errors_are_waited_for() {
        assert!(is_loading("PROVIDER_ERROR: HTTP 503"));
        assert!(is_loading(
            "PROVIDER_ERROR: HiveAgents /api/load returned HTTP 409"
        ));
        assert!(!is_loading("PROVIDER_ERROR: HTTP 401"));
        assert!(!is_loading(
            "PROVIDER_ERROR: HTTP 409 on /v1/chat/completions"
        ));
    }
}
