//! Where a run shows what it does and asks what it must. The terminal is one `Ui`; the TUI is another.
use hivecode_host::Event;
use serde_json::{Value, json};
use std::io::Write;

/// What a finished run reports.
pub struct Report {
    pub run_id: String,
    pub answer: String,
    pub integration: String,
    pub budget: Option<Value>,
    /// The run was in `plan` mode: its answer is a plan waiting to be approved.
    pub plan: bool,
    pub undoable: bool,
    /// Changed files an architecture decision makes `high` or `critical` to touch.
    pub risks: Vec<Value>,
    /// What the run was asked, shortened (the description of its checkpoint).
    pub objective: String,
    /// The files the run changed in the project.
    pub changed: Vec<String>,
}

pub trait Ui: Send + Sync {
    /// A progress line or a warning (`· ...`, `⚠ ...`).
    fn note(&self, text: &str);
    /// What the lead (`worker == None`) or a worker does.
    fn event(&self, worker: Option<&str>, event: &Event);
    /// A mutating tool in `approval` mode. Without anybody to ask, `false`.
    fn approve(&self, name: &str, arguments: &Value) -> bool;
    fn done(&self, report: &Report);
}

/// Wraps another `Ui` and counts every tool call by role, so the run's record says what each role used.
pub struct Counting {
    inner: std::sync::Arc<dyn Ui>,
    usage: std::sync::Mutex<
        std::collections::BTreeMap<String, std::collections::BTreeMap<String, u32>>,
    >,
}

impl Counting {
    pub fn new(inner: std::sync::Arc<dyn Ui>) -> Self {
        Self {
            inner,
            usage: Default::default(),
        }
    }

    pub fn usage(
        &self,
    ) -> std::collections::BTreeMap<String, std::collections::BTreeMap<String, u32>> {
        self.usage.lock().map(|u| u.clone()).unwrap_or_default()
    }
}

impl Ui for Counting {
    fn note(&self, text: &str) {
        self.inner.note(text);
    }
    fn event(&self, worker: Option<&str>, event: &Event) {
        if let Event::ToolStart { name, .. } = event {
            let role = worker
                .map_or("bee", |w| w.split('#').next().unwrap_or(w))
                .to_owned();
            if let Ok(mut usage) = self.usage.lock() {
                *usage
                    .entry(role)
                    .or_default()
                    .entry(name.clone())
                    .or_default() += 1;
            }
        }
        self.inner.event(worker, event);
    }
    fn approve(&self, name: &str, arguments: &Value) -> bool {
        self.inner.approve(name, arguments)
    }
    fn done(&self, report: &Report) {
        self.inner.done(report);
    }
}

/// The command line: `--headless` is NDJSON on stdout, otherwise text with progress on stderr.
pub struct Terminal {
    pub headless: bool,
}

fn yes(line: &str) -> bool {
    matches!(
        line.trim().to_lowercase().as_str(),
        "s" | "si" | "sí" | "y" | "yes"
    )
}

impl Ui for Terminal {
    fn note(&self, text: &str) {
        eprintln!("{text}");
    }

    fn event(&self, worker: Option<&str>, event: &Event) {
        match (worker, self.headless) {
            (Some(worker), true) => {
                if let Event::ToolStart { name, .. } = event {
                    println!(
                        "{}",
                        json!({"type": "worker_tool", "worker": worker, "name": name})
                    );
                }
            }
            (Some(worker), false) => match event {
                Event::ToolStart { name, .. } => eprintln!("  · {worker}: {name}"),
                Event::ToolDenied { name, reason } => eprintln!("  ✗ {worker}: {name}: {reason}"),
                _ => {}
            },
            (None, true) => {
                let line = match event {
                    Event::Text(text) => json!({"type": "text", "text": text}),
                    Event::ToolStart { name, arguments } => {
                        json!({"type": "tool_start", "name": name, "arguments": arguments})
                    }
                    Event::ToolDone { name, ok } => {
                        json!({"type": "tool_done", "name": name, "ok": ok})
                    }
                    Event::ToolDenied { name, reason } => {
                        json!({"type": "tool_denied", "name": name, "reason": reason})
                    }
                    Event::Waiting { message } => json!({"type": "waiting", "message": message}),
                    Event::Context {
                        tokens,
                        estimated,
                        window,
                    } => {
                        json!({"type": "context", "tokens": tokens, "estimated": estimated, "window": window})
                    }
                };
                println!("{line}");
            }
            (None, false) => match event {
                Event::ToolDenied { name, reason } => eprintln!("✗ {name}: {reason}"),
                Event::Text(text) => {
                    print!("{text}");
                    let _ = std::io::stdout().flush();
                }
                Event::ToolStart { name, .. } => eprintln!("· {name}"),
                Event::ToolDone { .. } => {}
                Event::Waiting { message } => eprintln!("⏳ {message}"),
                Event::Context { .. } => {}
            },
        }
    }

    fn approve(&self, name: &str, arguments: &Value) -> bool {
        use std::io::{BufRead, IsTerminal};
        if !std::io::stdin().is_terminal() {
            return false;
        }
        let shown: String = arguments.to_string().chars().take(300).collect();
        eprint!("¿Permitir {name} {shown}? [s/N] ");
        let mut line = String::new();
        std::io::stdin().lock().read_line(&mut line).is_ok() && yes(&line)
    }

    fn done(&self, report: &Report) {
        if self.headless {
            println!(
                "{}",
                json!({"type": "done", "run_id": report.run_id, "content": report.answer,
                    "integration": report.integration, "budget": report.budget,
                    "plan": report.plan, "undoable": report.undoable, "risks": report.risks})
            );
        } else {
            println!();
            if let Some(used) = &report.budget {
                eprintln!(
                    "· presupuesto usado: {} llamadas al modelo, {} de herramientas, {} tokens de salida",
                    used["model_calls"], used["tool_calls"], used["output_tokens"]
                );
            }
        }
    }
}
