//! `report_issue`: how an unattended run tells the person what is wrong with the environment (a file
//! that is missing, a credential that does not work, a tool that fails without saying why). Each report
//! is one JSON line in a log the person reads afterwards; the run goes on.
use hive_agent_core::{Tool, provider::CancellationToken};
use hivecode_host::{BoxFuture, Result, ToolSet};
use serde_json::{Value, json};
use std::{io::Write, path::PathBuf};

pub struct ReportTools {
    log: PathBuf,
}
impl ReportTools {
    pub fn new(log: impl Into<PathBuf>) -> Self {
        Self { log: log.into() }
    }
}

impl ToolSet for ReportTools {
    fn definitions(&self) -> Vec<Tool> {
        vec![Tool {
            name: "report_issue".into(),
            description: "Report a problem with the environment that you cannot fix yourself and that the person should know about: a missing file, a credential that does not work, a tool that fails without a clear error. It does not stop the run; keep working on what you can.".into(),
            parameters: json!({"type":"object","properties":{
                "kind":{"type":"string","enum":["missing_file","credential","tool_failure","other"]},
                "summary":{"type":"string","minLength":1,"maxLength":300},
                "detail":{"type":"string","maxLength":2000,"description":"What you tried and what you saw."}
            },"required":["kind","summary"],"additionalProperties":false}),
            allow_repeated_results: false,
        }]
    }

    // The log lives in hivecode's own state, not in the project, so it is not a change to the project.
    fn mutates(&self, _: &str, _: &Value) -> bool {
        false
    }

    fn execute<'a>(
        &'a self,
        _: &'a str,
        arguments: Value,
        _: &'a CancellationToken,
    ) -> BoxFuture<'a, Result<Value>> {
        Box::pin(async move {
            let at_ms = std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .map_or(0, |d| d.as_millis() as u64);
            let line = json!({"at_ms": at_ms, "kind": arguments["kind"],
                "summary": arguments["summary"], "detail": arguments["detail"]});
            if let Some(dir) = self.log.parent() {
                std::fs::create_dir_all(dir)?;
            }
            let mut file = std::fs::OpenOptions::new()
                .create(true)
                .append(true)
                .open(&self.log)?;
            writeln!(file, "{line}")?;
            Ok(json!({"ok": true, "note": "Reported. Continue with what you can do."}))
        })
    }
}
