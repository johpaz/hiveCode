use hive_agent_core::provider::CancellationToken;
use hivecode_host::ToolSet;
use hivecode_tools::ReportTools;
use serde_json::{Value, json};

#[tokio::test]
async fn a_report_is_appended_as_one_json_line_and_does_not_count_as_a_change() {
    let dir = tempfile::tempdir().unwrap();
    let log = dir.path().join("state").join("issues.jsonl");
    let tools = ReportTools::new(&log);
    assert!(!tools.mutates("report_issue", &json!({})));
    for summary in ["falta .env", "token vencido"] {
        let out = tools
            .execute(
                "report_issue",
                json!({"kind": "credential", "summary": summary}),
                &CancellationToken::default(),
            )
            .await
            .unwrap();
        assert_eq!(out["ok"], true);
    }
    let lines: Vec<Value> = std::fs::read_to_string(&log)
        .unwrap()
        .lines()
        .map(|l| serde_json::from_str(l).unwrap())
        .collect();
    assert_eq!(lines.len(), 2);
    assert_eq!(lines[1]["summary"], "token vencido");
    assert_eq!(lines[0]["kind"], "credential");
}
