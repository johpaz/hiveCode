//! `hivecode` — Rust command line, built on the Hive Agents SDK.
//!
//! Stage 1 of the port (see docs/rust-port.md): one agent, one turn, real tools. The provider is
//! taken from flags/environment; the key is read from `HIVECODE_API_KEY`, never from argv.
mod commands;
mod cron;
mod legacy;
mod notify;
mod profiles;
mod telegram;
mod tui;
mod tui_settings;
mod ui;
use hivecode_host::{Host, HostConfig, Mode};
use hivecode_store::{RunDoc, Store};
use hivecode_tools::{
    AdrTools, GitTools, IndexTools, McpTools, ReportTools, VerifyTools, load_config,
};
use hivecode_workspace::{Integration, Workspaces};
use serde_json::json;
use std::path::PathBuf;
use ui::{Report, Terminal, Ui};

const USAGE: &str = "uso: hivecode provider list|models|limits|status|get|load|presets|add|use|remove|key|import-legacy   hivecode mcp list|add|remove|enable|disable|test   hivecode onboard   hivecode cron add|list|enable|disable|run   hivecode skill list|show|match|check   hivecode notify telegram|webhook|status|test|remove   hivecode telegram allow|deny|list|run\n     hivecode doctor   hivecode init [--write]\n     hivecode [tui] [--model M] [--base-url URL] [--provider NOMBRE] [--preset ID] [--root DIR] [--mode ...]   (la TUI)\n     hivecode history [--limit N] [--json] [--db DIR]
     hivecode stats [--limit N] [--json] [--db DIR]\n     hivecode rollback <id-de-corrida> [--db DIR]\n     hivecode run [--headless] [--model M] [--base-url URL] [--preset ID] \
[--root DIR] [--db DIR] [--resume ID | --recover ID] [--mode plan|approval|auto] [--context-window TOKENS] [--notify] [--no-web] [--allow PROGRAMA]... <tarea>\n  \
clave del proveedor: variable HIVECODE_API_KEY\n";

#[derive(Clone)]
struct Args {
    headless: bool,
    model: Option<String>,
    base_url: Option<String>,
    preset: Option<String>,
    root: Option<PathBuf>,
    db: Option<PathBuf>,
    resume: Option<String>,
    /// Continue an interrupted run (implies `resume`): its unfinished turn is discarded and the task redone.
    recover: bool,
    allow: Vec<String>,
    no_web: bool,
    /// Tell the configured Telegram/webhook when the task ends (`hivecode notify`).
    notify: bool,
    mode: Option<Mode>,
    context_window: Option<u64>,
    /// A provider from `config.json` (the active one when omitted).
    provider_name: Option<String>,
    /// Media for the first turn (`--image PATH`; the TUI fills it from pasted images): each is
    /// `{"kind": "image", "media_type": ..., "data": <base64>}`.
    attachments: Vec<serde_json::Value>,
    prompt: String,
}

fn parse(mut args: impl Iterator<Item = String>, need_task: bool) -> Result<Args, String> {
    let mut parsed = Args {
        headless: false,
        model: None,
        base_url: None,
        preset: None,
        root: None,
        db: None,
        resume: None,
        recover: false,
        allow: vec![],
        no_web: false,
        notify: false,
        mode: None,
        context_window: None,
        provider_name: None,
        attachments: vec![],
        prompt: String::new(),
    };
    let mut words = vec![];
    while let Some(arg) = args.next() {
        let mut value = |name: &str| args.next().ok_or(format!("{name} necesita un valor"));
        match arg.as_str() {
            "--headless" => parsed.headless = true,
            "--no-web" => parsed.no_web = true,
            "--notify" => parsed.notify = true,
            "--model" => parsed.model = Some(value("--model")?),
            "--base-url" => parsed.base_url = Some(value("--base-url")?),
            "--preset" => parsed.preset = Some(value("--preset")?),
            "--provider" => parsed.provider_name = Some(value("--provider")?),
            "--root" => parsed.root = Some(value("--root")?.into()),
            "--resume" => parsed.resume = Some(value("--resume")?),
            "--recover" => {
                parsed.resume = Some(value("--recover")?);
                parsed.recover = true;
            }
            "--db" => parsed.db = Some(value("--db")?.into()),
            "--image" => parsed
                .attachments
                .push(image_attachment(&value("--image")?)?),
            "--allow" => parsed.allow.push(value("--allow")?),
            "--context-window" => {
                parsed.context_window = Some(
                    value("--context-window")?
                        .parse()
                        .map_err(|_| "--context-window: número de tokens")?,
                );
            }
            "--mode" => {
                let text = value("--mode")?;
                parsed.mode = Some(Mode::parse(&text).ok_or("--mode: plan, approval o auto")?);
            }
            flag if flag.starts_with("--") => return Err(format!("opción desconocida: {flag}")),
            _ => words.push(arg),
        }
    }
    parsed.prompt = words.join(" ");
    if need_task && parsed.prompt.trim().is_empty() && !parsed.recover {
        return Err("falta la tarea".into());
    }
    Ok(parsed)
}

/// The mode lives in `<home>/execution_mode`, shared with the TS version; no file means `plan`.
pub(crate) fn home() -> PathBuf {
    std::env::var_os("HIVE_HOME")
        .map(PathBuf::from)
        .or_else(|| std::env::var_os("HOME").map(|h| PathBuf::from(h).join(".hivecode")))
        .unwrap_or_else(|| PathBuf::from(".hivecode"))
}
fn saved_mode() -> Mode {
    std::fs::read_to_string(home().join("execution_mode"))
        .ok()
        .and_then(|text| Mode::parse(&text))
        .unwrap_or_default()
}

pub(crate) fn db_dir() -> PathBuf {
    std::env::var_os("HIVE_DB_PATH")
        .map(PathBuf::from)
        .unwrap_or_else(|| {
            let home = std::env::var_os("HIVE_HOME")
                .map(PathBuf::from)
                .or_else(|| std::env::var_os("HOME").map(|h| PathBuf::from(h).join(".hivecode")))
                .unwrap_or_else(|| PathBuf::from(".hivecode"));
            home.join("data").join("rust")
        })
}

#[tokio::main]
async fn main() {
    let mut args = std::env::args().skip(1);
    let first = args.next();
    // Without a command (or with `tui`) hivecode is the terminal UI.
    let tui_mode = matches!(first.as_deref(), None | Some("tui"))
        || first
            .as_deref()
            .is_some_and(|f| f.starts_with("--") && f != "--version");
    if tui_mode {
        let rest: Vec<String> = match first.as_deref() {
            Some("tui") | None => args.collect(),
            Some(flag) => std::iter::once(flag.to_owned()).chain(args).collect(),
        };
        match parse(rest.into_iter(), false) {
            Ok(base) => {
                if let Err(error) = tui::serve(base).await {
                    eprintln!("error: {error}");
                    std::process::exit(1);
                }
            }
            Err(message) => {
                eprintln!("{message}\n{USAGE}");
                std::process::exit(2);
            }
        }
        return;
    }
    match first.as_deref() {
        Some("run") => {}
        Some(
            command @ ("history" | "stats" | "rollback" | "provider" | "mcp" | "doctor" | "init"
            | "onboard" | "cron" | "skill" | "notify" | "telegram"),
        ) => {
            let rest: Vec<String> = args.collect();
            let outcome = match command {
                "history" => history(&rest),
                "stats" => stats(&rest),
                "provider" => commands::provider(rest),
                "mcp" if rest.first().is_some_and(|a| a == "test") => {
                    commands::mcp_test(rest[1..].to_vec()).await
                }
                "mcp" => commands::mcp(rest),
                "onboard" => commands::onboard(),
                "cron" => cron::command(rest).await,
                "skill" => commands::skill(rest),
                "notify" => notify::command(rest).await,
                "telegram" => telegram::command(rest).await,
                "doctor" => commands::doctor(),
                "init" => commands::init(rest),
                _ => rollback(&rest).await,
            };
            if let Err(error) = outcome {
                eprintln!("error: {error}");
                std::process::exit(1);
            }
            return;
        }
        Some("--version" | "-V") => {
            println!("hivecode {}", env!("CARGO_PKG_VERSION"));
            return;
        }
        _ => {
            eprint!("{USAGE}");
            std::process::exit(2);
        }
    }
    let args = match parse(args, true) {
        Ok(args) => args,
        Err(message) => {
            eprintln!("{message}\n{USAGE}");
            std::process::exit(2);
        }
    };
    let ui: std::sync::Arc<dyn Ui> = std::sync::Arc::new(Terminal {
        headless: args.headless,
    });
    if let Err(error) = run(args, ui, Default::default()).await {
        eprintln!("error: {error}");
        std::process::exit(1);
    }
}

/// Runs one task. A run that ends with an error is recorded as `failed` (with the error), never left
/// as `running`: that word is for a process that was cut, and `hivecode history` says "interrupted"
/// about it.
async fn run(
    args: Args,
    ui: std::sync::Arc<dyn Ui>,
    cancel: hivecode_host::CancellationToken,
) -> hivecode_host::Result<()> {
    let mut open: Option<(Store, RunDoc)> = None;
    let notify_on_error = args.notify;
    let outcome = run_body(args, ui, cancel, &mut open).await;
    if let (Err(error), Some((store, mut doc))) = (&outcome, open) {
        if notify_on_error {
            notify::announce(&notify::run_message(
                "tarea fallida",
                &doc.objective,
                "failed",
                "—",
                &doc.id,
                &error.to_string(),
            ))
            .await;
        }
        doc.status = "failed".into();
        doc.finished_ms = now_ms();
        doc.response = error.to_string().chars().take(2000).collect();
        let _ = store.record_run(&doc);
    }
    outcome
}

async fn run_body(
    args: Args,
    ui: std::sync::Arc<dyn Ui>,
    cancel: hivecode_host::CancellationToken,
    open: &mut Option<(Store, RunDoc)>,
) -> hivecode_host::Result<()> {
    let counting = std::sync::Arc::new(ui::Counting::new(ui));
    let ui: std::sync::Arc<dyn Ui> = counting.clone();
    commands::announce_legacy_import(&home());
    let settings = settings(&args)?;
    ensure_model_loaded(&args, &settings).await?;
    let (model, provider) = (settings.model.clone(), settings.provider.clone());
    // A run id sorts by start time and is unique even if the process id is reused.
    let started_ms = now_ms();
    let session = format!("run-{started_ms:013}-{}", std::process::id());
    // One database per process: the SDK sessions and hivecode's own history, reports and patches.
    let db = args.db.clone().unwrap_or_else(db_dir);
    let persistent = Store::open(&db)?;
    // Resuming continues the lead's conversation and the delegations of an earlier run; the work is
    // new (its own copy of the project, its own budget). The project is the earlier run's.
    let resumed = match args.resume.as_deref() {
        None => None,
        Some(id) => {
            let earlier = persistent
                .run(id)?
                .ok_or_else(|| format!("no existe la corrida {id} (mira hivecode history)"))?;
            if args.recover && !matches!(earlier.status.as_str(), "running" | "failed") {
                return Err(format!(
                    "la corrida {id} no está interrumpida ni falló (estado: {}); para continuarla usa --resume",
                    earlier.status
                )
                .into());
            }
            if earlier.rolled_back {
                ui.note(&format!(
                    "⚠ la corrida {id} se deshizo: el líder aún recuerda cambios que ya no están"
                ));
            }
            Some(earlier)
        }
    };
    // What the lead is asked to do. After a recovery it is the interrupted run's own task, with a note
    // that its work is still in the project: the discarded turn is not in the lead's memory.
    let objective = match (&resumed, args.recover) {
        (Some(earlier), true) => earlier.objective.clone(),
        _ => args.prompt.clone(),
    };
    let mode = args.mode.unwrap_or_else(saved_mode);
    let task_prompt = if args.recover {
        let extra = if args.prompt.trim().is_empty() {
            String::new()
        } else {
            format!(
                "\nIndicaciones nuevas de la persona: {}",
                args.prompt.trim()
            )
        };
        format!(
            "La corrida anterior se interrumpió a mitad de un turno y ese turno se descartó: no recuerdas lo que hacías en él. \
             Lo que ya habías hecho en el proyecto se conservó tal cual estaba. Mira primero el estado actual \
             (git_status y git_diff) y continúa desde ahí, sin rehacer lo que ya está.{extra}\n\nTarea original:\n{objective}"
        )
    } else if mode == Mode::Plan {
        // In the message, not the system prompt: the system prompt is part of the session, and a
        // plan that is approved runs in the same session in another mode.
        format!("{}{PLAN_MODE_NOTE}", args.prompt)
    } else {
        args.prompt.clone()
    };
    let lead_session = resumed
        .as_ref()
        .map(|r| {
            if r.lead_session.is_empty() {
                r.id.clone()
            } else {
                r.lead_session.clone()
            }
        })
        .unwrap_or_else(|| session.clone());
    // A task that may change files works in its own git worktree and is integrated at the end;
    // `plan` only reads, so it uses the project directly.
    let session_id = session.clone();
    let project = match (&args.root, &resumed) {
        (Some(root), _) => std::fs::canonicalize(root)?,
        (None, Some(earlier)) => std::fs::canonicalize(&earlier.project)?,
        (None, None) => std::fs::canonicalize(std::env::current_dir()?)?,
    };
    let workspaces = Workspaces::in_temp_dir();
    if args.recover
        && let Some(earlier) = &resumed
    {
        // The SDK's explicit recovery: the unfinished turn of the lead
        // is abandoned and the conversation goes back to what was committed before it. The
        // interrupted process must be gone; what its tools already did to the project is not undone.
        let store = persistent.sessions();
        let abandoned = hivecode_host::discard_unfinished(&store, "bee", &lead_session)?;
        persistent.record_run(&RunDoc {
            status: "abandoned".into(),
            ..earlier.clone()
        })?;
        ui.note(&format!(
            "· corrida {} descartada{}",
            earlier.id,
            if abandoned {
                " (se abandonó su turno inconcluso)"
            } else {
                " (no tenía un turno inconcluso)"
            }
        ));
    }
    // A recovered run keeps working in the copy the interrupted run left, with what it had done.
    let kept_copy = match (&resumed, args.recover) {
        (Some(earlier), true) => {
            let old = workspaces.assignment(&earlier.id, &project, mode != Mode::Plan);
            (old.isolated && old.worktree.is_dir()).then_some(old)
        }
        _ => None,
    };
    if args.recover && kept_copy.is_none() && mode != Mode::Plan {
        ui.note(
            "⚠ la copia de trabajo de la corrida interrumpida ya no existe: se empieza de cero",
        );
    }
    let reusing = kept_copy.is_some();
    let assignment =
        kept_copy.unwrap_or_else(|| workspaces.assignment(&session, &project, mode != Mode::Plan));
    if reusing {
        ui.note(&format!(
            "· se reutiliza la copia de trabajo de la corrida interrumpida: {}",
            assignment.worktree.display()
        ));
    } else if assignment.isolated {
        workspaces.prepare(&assignment, "HEAD").await.map_err(|e| {
            format!("{e}\n(los modos approval y auto necesitan un repositorio git con al menos un commit)")
        })?;
        ui.note(&format!(
            "· copia de trabajo: {}",
            assignment.worktree.display()
        ));
    }
    // The person's MCP servers (`<home>/mcp.json`). One that does not connect is reported and skipped.
    let servers = load_config(&home().join("mcp.json"), &|name| std::env::var(name).ok())?;
    let mcp = if servers.as_object().is_some_and(|s| !s.is_empty()) {
        let (tools, report) = McpTools::connect(servers).await?;
        if let Some(failed) = report["failed"].as_object() {
            for (name, why) in failed {
                ui.note(&format!("⚠ MCP «{name}» no conectó: {why}"));
            }
        }
        Some(std::sync::Arc::new(tools))
    } else {
        None
    };
    type Sets = Vec<std::sync::Arc<dyn hivecode_host::ToolSet>>;
    let tools_for = {
        let mcp = mcp.clone();
        move |root: &std::path::Path| -> Sets {
            let mut sets: Sets = vec![
                std::sync::Arc::new(GitTools::new(root)),
                std::sync::Arc::new(VerifyTools::new(root)),
                std::sync::Arc::new(IndexTools::new(root)),
                std::sync::Arc::new(AdrTools::new(root)),
                std::sync::Arc::new(ReportTools::new(home().join("issues.jsonl"))),
            ];
            if let Some(mcp) = &mcp {
                sets.push(mcp.clone());
            }
            sets
        }
    };
    let issues_before = issue_count();
    let extra_tools = tools_for(&assignment.worktree);
    let window = settings.window;
    let max_tool_calls = std::env::var("HIVECODE_AGENT_MAX_STEPS")
        .ok()
        .and_then(|v| v.parse().ok())
        .unwrap_or(200);
    let web = (!args.no_web).then(web_policy);
    // The record exists from the start: a run that is cut leaves it as "running", which is how
    // `hivecode history` knows it was interrupted and `--recover` finds it.
    let started = RunDoc {
        id: session_id.clone(),
        project: project.display().to_string(),
        objective: objective.chars().take(2000).collect(),
        mode: mode.as_str().to_owned(),
        lead_session: lead_session.clone(),
        resumed_from: resumed.as_ref().map(|r| r.id.clone()),
        started_ms,
        status: "running".into(),
        ..Default::default()
    };
    let _ = persistent.record_run(&started);
    *open = Some((persistent.clone(), started));
    let mut system = profiles::LEAD_PROMPT.to_owned();

    // The skills that fit the task (bundled, the person's, the project's): guidance added to the prompt.
    system.push_str(&hivecode_skills::prompt_section(
        &hivecode_skills::catalog(&home(), &project).0,
        &objective,
    ));
    let allowed_tools = None;
    let sessions = persistent.sessions();
    let store = Some(sessions.clone());
    let mut budget = None;
    // One budget for the whole run , when a limit is asked
    // for. The provider must report token usage: the SDK stops a run whose usage it cannot account for.
    let limits = budget_limits();
    if limits.1 {
        let shared = sessions.clone();
        let id = format!("hivecode.run.{session}");
        hivecode_host::open_budget(&shared, &id, &limits.0)?;
        budget = Some(hivecode_host::Budget {
            objective_id: id,
            depth: 0,
        });
    }
    let budget_for_report = budget.clone().zip(store.clone());
    let host = Host::open(HostConfig {
        db: db.clone(),
        root: assignment.worktree.clone(),
        provider,
        model,
        system: Some(system),
        agent: "bee".into(),
        session: lead_session.clone(),
        max_turns: hivecode_host::max_turns(),
        allowed_programs: args.allow,
        mode,
        context_window: window,
        extra_tools,
        store,
        budget,
        allowed_tools,
        web,
        max_tool_calls,
    })
    .map_err(|e| -> hivecode_host::Error {
        let text = e.to_string();
        if text.contains("SESSION_CONFIG_MISMATCH") {
            "la corrida se hizo con otras opciones (modelo, --no-web, servidores MCP o --context-window): repítelas igual para reanudarla".into()
        } else if text.contains("SESSION_INTERRUPTED") {
            "esa corrida se interrumpió a mitad de un turno y necesita recuperación explícita (todavía no está en hivecode)".into()
        } else {
            e
        }
    })?;
    host.attach(args.attachments.clone());
    // One agent, one turn: it reads, edits and checks the change itself.
    let answer = host
        .run(
            &task_prompt,
            &mut |event| ui.event(None, &event),
            &mut |name, arguments| ui.approve(name, arguments),
            &cancel,
        )
        .await?;
    let (answer, plan) = if mode == Mode::Plan {
        split_plan_marker(&answer)
    } else {
        (answer, false)
    };
    if let Some(mcp) = &mcp {
        mcp.close().await;
    }
    let integration = workspaces.integrate(&assignment).await;
    let patch = match &integration {
        Integration::Integrated { diff } => Some(diff.clone()),
        _ => None,
    };
    // How risky the changes were, by the project's own architecture decisions (`adrs/`).
    let risks: Vec<serde_json::Value> = match &patch {
        Some(diff) => {
            let adrs = hivecode_adr::load(&project);
            hivecode_adr::files_in_diff(diff)
                .iter()
                .map(|file| hivecode_adr::assess(&adrs, file))
                .filter(|a| a.risk >= hivecode_adr::Risk::High)
                .map(|a| {
                    json!({"path": a.file, "risk": a.risk.as_str(), "reason": a.reason,
                    "adr": a.adr.map(|f| f.display().to_string())})
                })
                .collect()
        }
        None => vec![],
    };
    for risk in &risks {
        ui.note(&format!(
            "⚠ riesgo {}: {} — {}",
            risk["risk"].as_str().unwrap_or(""),
            risk["path"].as_str().unwrap_or(""),
            risk["reason"].as_str().unwrap_or("")
        ));
    }
    let (status, note) = match &integration {
        Integration::Integrated { .. } => ("integrated", String::new()),
        Integration::Noop => ("noop", String::new()),
        Integration::Conflict { error, .. } => ("conflict", error.clone()),
        Integration::Failed { error } => ("failed", error.clone()),
    };
    // Only a finished integration removes the copy; otherwise it stays for inspection.
    if matches!(
        integration,
        Integration::Integrated { .. } | Integration::Noop
    ) {
        workspaces.cleanup(&assignment).await?;
    } else {
        ui.note(&format!(
            "⚠ no se pudo integrar ({status}): {note}\n  el trabajo queda en {}",
            assignment.worktree.display()
        ));
    }
    let reported = issue_count().saturating_sub(issues_before);
    if reported > 0 {
        ui.note(&format!(
            "⚠ el agente reportó {reported} problema(s) del entorno: {}",
            home().join("issues.jsonl").display()
        ));
    }
    let used = budget_for_report
        .and_then(|(b, store)| hivecode_host::budget_snapshot(&store, &b.objective_id).ok());
    // The run is recorded, and what it integrated is kept so `hivecode rollback` can undo it. A
    // failure to record never turns a finished run into an error.
    let has_patch = match &patch {
        Some(diff) => persistent
            .save_patch(&session_id, &project.display().to_string(), diff)
            .unwrap_or(false),
        None => false,
    };
    // From here the run is finished: the final record below replaces the `running` one.
    *open = None;
    let recorded = persistent.record_run(&RunDoc {
        id: session_id.clone(),
        project: project.display().to_string(),
        objective: objective.chars().take(2000).collect(),
        mode: mode.as_str().to_owned(),
        lead_session: lead_session.clone(),
        resumed_from: resumed.as_ref().map(|r| r.id.clone()),
        started_ms,
        finished_ms: now_ms(),
        status: "completed".into(),
        integration: status.to_owned(),
        budget: used.clone(),
        response: answer.chars().take(2000).collect(),
        has_patch,
        rolled_back: false,
        tool_usage: counting.usage(),
        ..Default::default()
    });
    if let Err(error) = recorded {
        ui.note(&format!("⚠ no se pudo guardar el historial: {error}"));
    }
    if args.notify {
        notify::announce(&notify::run_message(
            "tarea terminada",
            &objective,
            "completed",
            status,
            &session_id,
            &answer,
        ))
        .await;
    }
    ui.done(&Report {
        run_id: session_id,
        answer,
        integration: status.to_owned(),
        budget: used,
        plan,
        undoable: has_patch,
        risks,
        objective: objective.chars().take(120).collect(),
        changed: patch
            .as_deref()
            .map(hivecode_adr::files_in_diff)
            .unwrap_or_default(),
    });
    Ok(())
}

/// `web_fetch` is on by default (public hosts only, as the SDK enforces); `web_search` needs a
/// Brave key in `HIVECODE_BRAVE_API_KEY` (there is no scraping fallback).
fn web_policy() -> serde_json::Value {
    let mut policy = json!({});
    if let Ok(key) = std::env::var("HIVECODE_BRAVE_API_KEY")
        && !key.is_empty()
    {
        policy["search"] = json!({"kind": "brave", "api_key": key});
    }
    policy
}

/// The run budget from `HIVECODE_BUDGET_*` (model calls, tool calls, total output tokens, minutes);
/// the flag says whether any of them was set.
fn budget_limits() -> (hivecode_host::BudgetLimits, bool) {
    let env = |name: &str| std::env::var(name).ok().and_then(|v| v.parse::<u64>().ok());
    let mut limits = hivecode_host::BudgetLimits::default();
    let mut any = false;
    if let Some(v) = env("HIVECODE_BUDGET_MODEL_CALLS") {
        limits.max_model_calls = v as u32;
        any = true;
    }
    if let Some(v) = env("HIVECODE_BUDGET_TOOL_CALLS") {
        limits.max_tool_calls = v as u32;
        any = true;
    }
    if let Some(v) = env("HIVECODE_BUDGET_OUTPUT_TOKENS") {
        limits.max_total_output_tokens = v;
        any = true;
    }
    if let Some(v) = env("HIVECODE_BUDGET_MINUTES") {
        limits.max_run_ms = Some(v * 60_000);
        any = true;
    }
    (limits, any)
}

/// What the lead is told in `plan` mode. The marker is how it says its answer is a plan waiting for
/// approval (and not just an answer): there is no classifier of tasks deciding that for it.
const PLAN_MODE_NOTE: &str = "\n\n[Modo plan: no cambies nada. Si la tarea pide cambios, responde con un plan claro \
(pasos ordenados, archivos afectados, riesgos y cómo se verificará) y escribe `[PLAN]` en la última línea, para que la persona lo apruebe. \
Si solo es una pregunta, respóndela sin esa línea.]";

/// The answer without its `[PLAN]` marker, and whether it had one.
fn split_plan_marker(answer: &str) -> (String, bool) {
    let trimmed = answer.trim_end();
    match trimmed.strip_suffix("[PLAN]") {
        Some(rest) => (rest.trim_end().to_owned(), true),
        None => (answer.to_owned(), false),
    }
}

/// Reports the agent has filed so far (`report_issue`), one per line of the log.
fn issue_count() -> usize {
    std::fs::read_to_string(home().join("issues.jsonl")).map_or(0, |text| text.lines().count())
}

fn now_ms() -> u64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |d| d.as_millis() as u64)
}

/// `--db DIR` (anywhere in the arguments) or the default database; the rest, in order.
fn split_db(args: &[String]) -> (PathBuf, Vec<String>) {
    let mut db = None;
    let mut rest = vec![];
    let mut iter = args.iter();
    while let Some(arg) = iter.next() {
        if arg == "--db" {
            db = iter.next().map(PathBuf::from);
        } else {
            rest.push(arg.clone());
        }
    }
    (db.unwrap_or_else(db_dir), rest)
}

/// `hivecode history`: the newest runs first.
fn history(args: &[String]) -> hivecode_host::Result<()> {
    let (db, rest) = split_db(args);
    let json_out = rest.iter().any(|a| a == "--json");
    let limit = rest
        .iter()
        .position(|a| a == "--limit")
        .and_then(|i| rest.get(i + 1))
        .map(|v| v.parse::<usize>().map_err(|_| "--limit: un número"))
        .transpose()?
        .unwrap_or(20);
    let runs = Store::open(&db)?.runs(limit)?;
    if json_out {
        println!("{}", serde_json::to_string(&runs)?);
        return Ok(());
    }
    if runs.is_empty() {
        println!("Sin corridas todavía.");
    }
    for run in runs {
        let marks = format!(
            "{}{}{}",
            if run.status == "running" {
                format!(" ⚠ interrumpida: hivecode run --recover {}", run.id)
            } else {
                String::new()
            },
            if run.rolled_back {
                " ↩ deshecha"
            } else if run.has_patch {
                " ⟲ se puede deshacer"
            } else {
                ""
            },
            run.route
                .as_deref()
                .map(|r| format!(" · {r}"))
                .unwrap_or_default()
        );
        let objective: String = run
            .objective
            .lines()
            .next()
            .unwrap_or("")
            .chars()
            .take(70)
            .collect();
        println!(
            "{}  {:<10} {:<10}{marks}\n    {objective}",
            run.id, run.status, run.integration
        );
    }
    Ok(())
}

/// `hivecode rollback <run>`: undoes what a run integrated into its project.
async fn rollback(args: &[String]) -> hivecode_host::Result<()> {
    let (db, rest) = split_db(args);
    let id = rest
        .first()
        .ok_or("indica la corrida: hivecode rollback <id> (mira hivecode history)")?;
    let store = Store::open(&db)?;
    let (project, _) = undo_run(&store, id).await?;
    println!("Deshecha la corrida {id} en {project}.");
    Ok(())
}

/// Undoes what a run integrated (the CLI and the TUI share this). Returns the project and how many
/// files the patch touched.
pub(crate) async fn undo_run(store: &Store, id: &str) -> hivecode_host::Result<(String, usize)> {
    let run = store
        .run(id)?
        .ok_or_else(|| format!("no existe la corrida {id}"))?;
    if run.rolled_back {
        return Err(format!("la corrida {id} ya se deshizo").into());
    }
    let patch = store.patch(id)?.ok_or_else(|| {
        format!("la corrida {id} no dejó cambios que deshacer (no integró nada, o eran demasiado grandes para guardarse)")
    })?;
    Workspaces::in_temp_dir()
        .revert(std::path::Path::new(&patch.project), &patch.diff)
        .await?;
    store.mark_rolled_back(id)?;
    let files = hivecode_adr::files_in_diff(&patch.diff).len();
    Ok((patch.project, files))
}

/// An image file as an attachment for the model. The type comes from what the file starts with, not
/// from its name; what is not a PNG, JPEG, GIF or WebP is refused.
pub(crate) fn image_attachment(path: &str) -> Result<serde_json::Value, String> {
    use base64::Engine;
    let bytes = std::fs::read(path).map_err(|e| format!("--image {path}: {e}"))?;
    let media_type = image_media_type(&bytes)
        .ok_or_else(|| format!("--image {path}: no es una imagen PNG, JPEG, GIF o WebP"))?;
    if bytes.len() > 6 * 1024 * 1024 {
        return Err(format!("--image {path}: pesa más de 6 MiB"));
    }
    Ok(json!({
        "kind": "image",
        "media_type": media_type,
        "data": base64::engine::general_purpose::STANDARD.encode(&bytes),
        "name": std::path::Path::new(path).file_name().map(|n| n.to_string_lossy().into_owned()),
    }))
}

fn image_media_type(bytes: &[u8]) -> Option<&'static str> {
    match bytes {
        [0x89, b'P', b'N', b'G', ..] => Some("image/png"),
        [0xFF, 0xD8, 0xFF, ..] => Some("image/jpeg"),
        [b'G', b'I', b'F', b'8', ..] => Some("image/gif"),
        [
            b'R',
            b'I',
            b'F',
            b'F',
            _,
            _,
            _,
            _,
            b'W',
            b'E',
            b'B',
            b'P',
            ..,
        ] => Some("image/webp"),
        _ => None,
    }
}

/// A HiveAgents backend loads a model only when asked. Before a run it is made sure the model is
/// there, loaded the way the person set it up (vision projector, recommended config); when it already
/// is, this returns at once. Other providers have nothing to load.
async fn ensure_model_loaded(args: &Args, settings: &Settings) -> hivecode_host::Result<()> {
    let config = hivecode_config::Config::load(&home())?;
    let Some(resolved) = config.resolve(args.provider_name.as_deref())? else {
        return Ok(());
    };
    let (name, model, window) = (resolved.name, settings.model.clone(), settings.window);
    tokio::task::spawn_blocking(move || {
        commands::hiveagents_load(&config, &name, &model, window, &mut |_, _| {})
            .map_err(|e| e.to_string())
    })
    .await
    .map_err(|e| e.to_string())??;
    Ok(())
}

/// What a run needs from the providers: flags win over the environment, which wins over the
/// provider in `config.json` (the active one, or `--provider`).
struct Settings {
    model: String,
    provider: serde_json::Value,
    window: Option<u64>,
}

fn settings(args: &Args) -> hivecode_host::Result<Settings> {
    let env = |name: &str| std::env::var(name).ok();
    let config = hivecode_config::Config::load(&home())?;
    let resolved = config.resolve(args.provider_name.as_deref())?;
    let configured = resolved.as_ref().map(|r| &r.provider);
    let model = args
        .model
        .clone()
        .or_else(|| env("HIVECODE_MODEL"))
        .or_else(|| configured.and_then(|p| p.model.clone()))
        .ok_or("indica el modelo con --model o HIVECODE_MODEL, o configura un proveedor: hivecode provider add")?;
    let mut provider = json!({});
    if let Some(preset) = args
        .preset
        .clone()
        .or_else(|| configured.and_then(|p| p.preset.clone()))
    {
        provider["preset"] = json!(preset);
    }
    if let Some(url) = args
        .base_url
        .clone()
        .or_else(|| env("HIVECODE_BASE_URL"))
        .or_else(|| configured.and_then(|p| p.base_url.clone()))
    {
        provider["base_url"] = json!(url);
    }
    // The keyring is asked only when the environment has no key.
    if let Some((key, _)) = hivecode_config::find_key(
        resolved.as_ref(),
        hivecode_config::default_secrets(&env).as_ref(),
        &env,
    ) {
        provider["api_key"] = json!(key);
    }
    // The window comes from what the person said, else from the model catalog's record of this model.
    let known = configured.and_then(|p| p.limits.get(&model).copied());
    let window = args
        .context_window
        .or_else(|| env("HIVECODE_CONTEXT_WINDOW").and_then(|v| v.parse().ok()))
        .or_else(|| configured.and_then(|p| p.context_window))
        .or_else(|| known.and_then(|l| l.context_window));
    let output = known.and_then(|l| l.max_output_tokens);
    Ok(Settings {
        model,
        provider: managed_hiveagents(with_limits(provider, window, output), window),
        window,
    })
}

/// Plazo de una respuesta completa, streaming incluido. El del SDK es de 60 s: un modelo local de 35B
/// escribiendo un archivo largo, o uno que razona antes de contestar, lo supera.
const RESPONSE_TIMEOUT_MS: u64 = 600_000;

/// Output tokens a request may use when nothing derives it from the window. The SDK falls back to
/// 4096, and for a model that thinks (Gemini) the thinking counts: 3.9k tokens of reasoning left 164 for
/// the answer, which was cut off.
const DEFAULT_OUTPUT_TOKENS: u64 = 32_768;

/// Gives the provider the timeout and output limit an agent needs, unless the configuration already
/// set them. A person's context window still derives the output limit (15% of it).
fn with_limits(
    mut provider: serde_json::Value,
    window: Option<u64>,
    output: Option<u64>,
) -> serde_json::Value {
    if provider.get("timeout_ms").is_none() {
        provider["timeout_ms"] = json!(RESPONSE_TIMEOUT_MS);
    }
    // What the catalog says the model can write, up to what one request of a run may use. With no
    // record of the model and no window, the fixed default stands in.
    if provider.get("default_max_output_tokens").is_none() {
        if let Some(output) = output {
            provider["default_max_output_tokens"] = json!(output.min(DEFAULT_OUTPUT_TOKENS));
        } else if window.is_none() {
            provider["default_max_output_tokens"] = json!(DEFAULT_OUTPUT_TOKENS);
        }
    }
    provider
}

/// HiveAgents serves one model at a time and has to be told to load it. The SDK's own `hiveagents`
/// provider does that (asks the backend to load the model and waits until it is ready); the generic
/// OpenAI-compatible preset only sends the request, which the server answers with 503 while the model
/// is not there. Any other provider is returned as it is.
fn managed_hiveagents(provider: serde_json::Value, window: Option<u64>) -> serde_json::Value {
    if provider["preset"] != "hiveagents" {
        return provider;
    }
    let base_url = provider["base_url"]
        .as_str()
        .map(str::to_owned)
        .or_else(|| {
            hive_agent_core::provider::presets()
                .iter()
                .find(|p| p.id == "hiveagents")
                .map(|p| p.base_url.to_string())
        });
    // The SDK cuts any request at 60 s, streaming included. A local model writing a long file takes
    // longer than that, so a whole answer is allowed ten minutes.
    let mut managed = json!({"kind": "hiveagents", "base_url": base_url, "timeout_ms": 600_000});
    if let Some(key) = provider.get("api_key") {
        managed["api_key"] = key.clone();
    }
    if let Some(window) = window {
        managed["context_window"] = json!(window);
    }
    managed
}

#[cfg(test)]
mod plan_marker_tests {
    use super::split_plan_marker;

    #[test]
    fn a_plan_is_marked_on_its_last_line_and_an_ordinary_answer_is_not() {
        assert_eq!(
            split_plan_marker("1. leer\n2. corregir\n[PLAN]\n"),
            ("1. leer\n2. corregir".to_owned(), true)
        );
        assert_eq!(
            split_plan_marker("sí, es así"),
            ("sí, es así".to_owned(), false)
        );
        assert_eq!(
            split_plan_marker("el marcador [PLAN] va al final"),
            ("el marcador [PLAN] va al final".to_owned(), false)
        );
    }
}

#[cfg(test)]
mod managed_provider_tests {
    use super::*;

    #[test]
    fn every_provider_gets_a_long_timeout_and_an_output_limit_that_leaves_room_to_think() {
        let plain = with_limits(json!({"preset": "gemini"}), None, None);
        assert_eq!(plain["timeout_ms"], 600_000);
        assert_eq!(plain["default_max_output_tokens"], 32_768);
        // A window derives the limit by itself, and what the person set is kept.
        let windowed = with_limits(
            json!({"preset": "gemini", "timeout_ms": 5_000}),
            Some(100_000),
            None,
        );
        assert_eq!(windowed["timeout_ms"], 5_000);
        assert!(windowed.get("default_max_output_tokens").is_none());
        // The catalog's output limit of the model is used, within what a request may take.
        let known = with_limits(json!({"preset": "gemini"}), Some(1_048_576), Some(65_536));
        assert_eq!(known["default_max_output_tokens"], 32_768);
        let small = with_limits(json!({"preset": "x"}), Some(1_048_576), Some(8_192));
        assert_eq!(small["default_max_output_tokens"], 8_192);
    }

    #[test]
    fn hiveagents_gets_the_managed_provider_and_the_rest_are_left_alone() {
        let managed = managed_hiveagents(
            json!({"preset": "hiveagents", "api_key": "k"}),
            Some(64_000),
        );
        assert_eq!(managed["kind"], "hiveagents");
        assert_eq!(managed["base_url"], "https://llm.hiveagents.io/v1");
        assert_eq!(managed["api_key"], "k");
        assert_eq!(managed["context_window"], 64_000);
        assert_eq!(
            managed["timeout_ms"], 600_000,
            "a long answer from a local model is not cut at 60 s"
        );
        assert!(
            managed.get("preset").is_none(),
            "the managed config does not take a preset"
        );
        let own = managed_hiveagents(
            json!({"preset": "hiveagents", "base_url": "http://x/v1"}),
            None,
        );
        assert_eq!(own["base_url"], "http://x/v1");
        assert!(own.get("context_window").is_none());
        let other = json!({"preset": "deepseek", "api_key": "k"});
        assert_eq!(managed_hiveagents(other.clone(), None), other);
    }
}

/// `hivecode stats`: what the last runs did and cost, by route. Only what the history reliably holds:
/// how each one ended, how often it needed repair or was undone, and the budget it used.
fn stats(args: &[String]) -> hivecode_host::Result<()> {
    let (db, rest) = split_db(args);
    let limit = rest
        .iter()
        .position(|a| a == "--limit")
        .and_then(|i| rest.get(i + 1))
        .map(|v| v.parse::<usize>().map_err(|_| "--limit: un número"))
        .transpose()?
        .unwrap_or(200);
    let runs = Store::open(&db)?.runs(limit)?;
    let report = commands::run_stats(&runs);
    if rest.iter().any(|a| a == "--json") {
        println!("{report}");
        return Ok(());
    }
    commands::print_stats(&report);
    Ok(())
}
