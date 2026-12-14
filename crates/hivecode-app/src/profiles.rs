//! The one agent of hivecode: BEE talks to the person and does the work itself.
//!
//! There are no fixed roles. Writing and checking a change need the whole context of that change;
//! measured on the same task, splitting them among builders and a verifier took 4 to 6 times longer
//! with no better result, and handing the reading to read-only explorers was slower still (Gemini
//! 65 s alone vs 136 s, DeepSeek 16 s vs 51 s, Qwen4 local 50 s vs more than 680 s) with equivalent
//! answers. So the agent reads, edits and checks on its own.
pub struct Profile {
    pub id: &'static str,
    pub name: &'static str,
    /// Tool names this profile is offered. A tool the host does not have is simply absent.
    pub tools: Vec<&'static str>,
}

pub const LEAD: &str = "bee";

const READ: &[&str] = &[
    "fs_read",
    "fs_list",
    "fs_glob",
    "fs_grep",
    "git_status",
    "git_diff",
    "git_log",
    "outline",
    "find_symbol",
    "dependents",
    "tests_for",
    "adr_check",
    "adr_search",
    "report_issue",
    "web_fetch",
    "web_search",
];
const WRITE: &[&str] = &[
    "fs_write",
    "fs_edit",
    "command_run",
    "verify_plan",
    "verify_run",
];

/// The system prompt. Short on purpose: it says who it is, not a procedure.
pub const LEAD_PROMPT: &str = "Eres hivecode, un agente de código. Trabaja dentro del proyecto con las herramientas \
disponibles y responde de forma breve y exacta. Lees, editas y compruebas tú mismo.";

pub fn all() -> Vec<Profile> {
    vec![Profile {
        id: LEAD,
        name: "BEE",
        tools: READ.iter().chain(WRITE).copied().collect(),
    }]
}

pub fn find(id: &str) -> Option<Profile> {
    all().into_iter().find(|p| p.id == id)
}
