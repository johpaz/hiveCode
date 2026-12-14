//! One full turn against a local fake OpenAI-compatible server: the model asks for a file, the
//! host runs the sandboxed tool, the model answers with what it read. No real provider is used.
use hivecode_host::{Event, Host, HostConfig, Mode};
use serde_json::{Value, json};
use std::path::Path;
use std::sync::{Arc, Mutex};
use tokio::{
    io::{AsyncReadExt, AsyncWriteExt},
    net::TcpListener,
};

fn sse(chunks: &[Value]) -> String {
    let mut body: String = chunks.iter().map(|c| format!("data: {c}\n\n")).collect();
    body.push_str("data: [DONE]\n\n");
    format!(
        "HTTP/1.1 200 OK\r\ncontent-type: text/event-stream\r\ncontent-length: {}\r\nconnection: close\r\n\r\n{body}",
        body.len()
    )
}

async fn read_request(socket: &mut tokio::net::TcpStream) -> String {
    let mut data = Vec::new();
    let mut buffer = [0u8; 4096];
    loop {
        let read = socket.read(&mut buffer).await.unwrap();
        data.extend_from_slice(&buffer[..read]);
        let text = String::from_utf8_lossy(&data).into_owned();
        if let Some(split) = text.find("\r\n\r\n") {
            let length = text[..split]
                .to_ascii_lowercase()
                .lines()
                .find_map(|l| {
                    l.strip_prefix("content-length:")
                        .map(|v| v.trim().parse::<usize>().unwrap())
                })
                .unwrap_or(0);
            if data.len() >= split + 4 + length {
                return text[split + 4..].to_owned();
            }
        }
        if read == 0 {
            return String::new();
        }
    }
}

fn tool_call(name: &str, arguments: Value) -> String {
    sse(&[
        json!({"choices":[{"index":0,"delta":{"tool_calls":[{"index":0,"id":"c1","type":"function","function":{"name":name,"arguments":arguments.to_string()}}]},"finish_reason":null}]}),
        json!({"choices":[{"index":0,"delta":{},"finish_reason":"tool_calls"}]}),
        json!({"choices":[],"usage":{"prompt_tokens":10,"completion_tokens":5}}),
    ])
}
fn answer(text: &str) -> String {
    sse(&[
        json!({"choices":[{"index":0,"delta":{"content":text},"finish_reason":null}]}),
        json!({"choices":[{"index":0,"delta":{},"finish_reason":"stop"}]}),
        json!({"choices":[],"usage":{"prompt_tokens":20,"completion_tokens":6}}),
    ])
}

/// Serves the scripted replies in order and records every request body.
async fn fake(script: Vec<String>) -> (u16, Arc<Mutex<Vec<String>>>) {
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let port = listener.local_addr().unwrap().port();
    let bodies: Arc<Mutex<Vec<String>>> = Arc::default();
    let seen = bodies.clone();
    tokio::spawn(async move {
        for reply in script {
            let (mut socket, _) = listener.accept().await.unwrap();
            let request = read_request(&mut socket).await;
            seen.lock().unwrap().push(request);
            socket.write_all(reply.as_bytes()).await.unwrap();
        }
    });
    (port, bodies)
}

fn host(port: u16, project: &Path, state: &Path, mode: Mode) -> Host {
    host_with_programs(port, project, state, mode, vec![])
}

fn host_with_programs(
    port: u16,
    project: &Path,
    state: &Path,
    mode: Mode,
    allowed_programs: Vec<String>,
) -> Host {
    Host::open(HostConfig {
        db: state.join("db"),
        root: project.to_owned(),
        provider: json!({"base_url": format!("http://127.0.0.1:{port}/v1"), "api_key": "fake"}),
        model: "fake-model".into(),
        system: Some("Eres un agente de código.".into()),
        agent: "bee".into(),
        session: "s1".into(),
        max_turns: 6,
        allowed_programs,
        mode,
        context_window: None,
        max_tool_calls: 50,
        extra_tools: vec![],
        store: None,
        budget: None,
        allowed_tools: None,
        web: None,
    })
    .unwrap()
}

#[tokio::test]
async fn a_turn_reads_a_file_through_the_sdk_tools_and_answers() {
    let (port, bodies) = fake(vec![
        tool_call("fs_read", json!({"path":"hello.txt"})),
        answer("El archivo dice hola"),
    ])
    .await;
    let project = tempfile::tempdir().unwrap();
    std::fs::write(project.path().join("hello.txt"), "contenido-secreto-42").unwrap();
    let state = tempfile::tempdir().unwrap();
    let host = host(port, project.path(), state.path(), Mode::Plan);
    let mut events = vec![];
    let text = host
        .run(
            "Lee hello.txt",
            &mut |e| events.push(e),
            &mut |_, _| false,
            &Default::default(),
        )
        .await
        .unwrap();
    assert_eq!(text, "El archivo dice hola");
    assert!(events.contains(&Event::ToolDone {
        name: "fs_read".into(),
        ok: true
    }));
    let bodies = bodies.lock().unwrap();
    assert_eq!(bodies.len(), 2);
    assert!(bodies[1].contains("contenido-secreto-42"));
}

#[tokio::test]
async fn plan_mode_blocks_writes_and_tells_the_model_why() {
    let (port, bodies) = fake(vec![
        tool_call("fs_write", json!({"path":"src/nuevo.txt","content":"x"})),
        answer("No pude escribir; dejo el plan"),
    ])
    .await;
    let project = tempfile::tempdir().unwrap();
    let state = tempfile::tempdir().unwrap();
    let host = host(port, project.path(), state.path(), Mode::Plan);
    let mut events = vec![];
    let mut asked = false;
    host.run(
        "Crea nuevo.txt",
        &mut |e| events.push(e),
        &mut |_, _| {
            asked = true;
            true
        },
        &Default::default(),
    )
    .await
    .unwrap();
    assert!(
        !project.path().join("src").exists(),
        "plan mode must not write"
    );
    assert!(!asked, "plan mode never asks: it refuses");
    assert!(
        events
            .iter()
            .any(|e| matches!(e, Event::ToolDenied { name, .. } if name == "fs_write"))
    );
    assert!(bodies.lock().unwrap()[1].contains("plan mode does not allow changes"));
}

#[tokio::test]
async fn approval_mode_asks_and_respects_the_answer() {
    for (accept, written) in [(true, true), (false, false)] {
        let (port, _) = fake(vec![
            tool_call("fs_write", json!({"path":"src/nuevo.txt","content":"hola"})),
            answer("listo"),
        ])
        .await;
        let project = tempfile::tempdir().unwrap();
        let state = tempfile::tempdir().unwrap();
        let host = host(port, project.path(), state.path(), Mode::Approval);
        let mut asked = vec![];
        let mut events = vec![];
        host.run(
            "Crea nuevo.txt",
            &mut |event| events.push(event),
            &mut |name, arguments| {
                asked.push((name.to_owned(), arguments.clone()));
                accept
            },
            &Default::default(),
        )
        .await
        .unwrap();
        let arguments = json!({"path":"src/nuevo.txt","content":"hola","create_dirs":true});
        assert_eq!(asked, vec![("fs_write".into(), arguments.clone())]);
        assert!(events.contains(&Event::ToolStart {
            name: "fs_write".into(),
            arguments,
        }));
        assert_eq!(project.path().join("src").exists(), written);
        if written {
            assert_eq!(
                std::fs::read_to_string(project.path().join("src/nuevo.txt")).unwrap(),
                "hola"
            );
        }
    }
}

#[tokio::test]
async fn auto_write_creates_parent_directories_unless_explicitly_disabled() {
    for (arguments, written) in [
        (json!({"path":"src/deep/new.ts","content":"hola"}), true),
        (
            json!({"path":"src/deep/new.ts","content":"hola","create_dirs":false}),
            false,
        ),
    ] {
        let (port, bodies) = fake(vec![tool_call("fs_write", arguments), answer("listo")]).await;
        let project = tempfile::tempdir().unwrap();
        let state = tempfile::tempdir().unwrap();
        let host = host(port, project.path(), state.path(), Mode::Auto);
        let mut events = vec![];
        host.run(
            "Crea el archivo",
            &mut |event| events.push(event),
            &mut |_, _| panic!("auto mode never asks"),
            &Default::default(),
        )
        .await
        .unwrap();
        assert_eq!(project.path().join("src").exists(), written);
        if written {
            assert_eq!(
                std::fs::read_to_string(project.path().join("src/deep/new.ts")).unwrap(),
                "hola"
            );
        } else {
            assert!(bodies.lock().unwrap()[1].contains("parent directory does not exist"));
        }
        assert!(events.contains(&Event::ToolDone {
            name: "fs_write".into(),
            ok: written,
        }));
    }
}

#[cfg(unix)]
#[tokio::test]
async fn command_done_reports_only_a_successful_exit_as_ok() {
    let cases = [
        (
            json!({"program":"sh","args":["-c","exit 0"]}),
            true,
            Some(0),
            Some(false),
            None,
        ),
        (
            json!({"program":"sh","args":["-c","exit 0"],"timeout_ms":180000}),
            true,
            Some(0),
            Some(false),
            None,
        ),
        (
            json!({"program":"sh","args":["-c","exit 0"],"timeout_ms":600000}),
            true,
            Some(0),
            Some(false),
            None,
        ),
        (
            json!({"program":"sh","args":["-c","exit 0"],"timeout_ms":600001}),
            false,
            None,
            None,
            Some("timeout_ms exceeds the policy maximum"),
        ),
        (
            json!({"program":"sh","args":["-c","exit 7"]}),
            false,
            Some(7),
            Some(false),
            None,
        ),
        (
            json!({"program":"sh","args":["-c","exec sleep 2"],"timeout_ms":10}),
            false,
            None,
            Some(true),
            None,
        ),
        (
            json!({"program":"sh","args":["-c","kill -TERM $$"]}),
            false,
            None,
            Some(false),
            None,
        ),
        (
            json!({"program":"hivecode-test-missing-executable"}),
            false,
            None,
            None,
            Some("could not start"),
        ),
    ];
    for (arguments, ok, exit_code, timed_out, error) in cases {
        let effective_timeout = arguments["timeout_ms"].as_u64().unwrap_or(180_000);
        let (port, bodies) = fake(vec![tool_call("command_run", arguments), answer("listo")]).await;
        let project = tempfile::tempdir().unwrap();
        let state = tempfile::tempdir().unwrap();
        let host = host_with_programs(
            port,
            project.path(),
            state.path(),
            Mode::Auto,
            vec!["sh".into(), "hivecode-test-missing-executable".into()],
        );
        let mut events = vec![];
        host.run(
            "Ejecuta el comando",
            &mut |event| events.push(event),
            &mut |_, _| panic!("auto mode never asks"),
            &Default::default(),
        )
        .await
        .unwrap();
        assert!(events.contains(&Event::ToolDone {
            name: "command_run".into(),
            ok,
        }));
        assert!(events.iter().any(|event| matches!(
            event,
            Event::ToolStart { name, arguments }
                if name == "command_run" && arguments["timeout_ms"] == effective_timeout
        )));
        let bodies = bodies.lock().unwrap();
        assert_eq!(bodies.len(), 2);
        let initial: Value = serde_json::from_str(&bodies[0]).unwrap();
        let command = initial["tools"]
            .as_array()
            .unwrap()
            .iter()
            .find(|tool| tool["function"]["name"] == "command_run")
            .unwrap();
        let timeout = &command["function"]["parameters"]["properties"]["timeout_ms"];
        assert_eq!(timeout["default"], 180_000);
        assert_eq!(timeout["maximum"], 600_000);
        let request: Value = serde_json::from_str(&bodies[1]).unwrap();
        let tool = request["messages"]
            .as_array()
            .unwrap()
            .iter()
            .find(|message| message["role"] == "tool")
            .unwrap();
        let reply: Value = serde_json::from_str(tool["content"].as_str().unwrap()).unwrap();
        assert_eq!(reply["exit_code"].as_i64(), exit_code);
        assert_eq!(reply["timed_out"].as_bool(), timed_out);
        if let Some(error) = error {
            assert_eq!(reply["ok"], false);
            assert!(reply["error"].as_str().unwrap().contains(error));
        }
    }
}

#[tokio::test]
async fn auto_mode_writes_without_asking_and_reads_never_ask() {
    let (port, _) = fake(vec![
        tool_call("fs_write", json!({"path":"a.txt","content":"hola"})),
        answer("hecho"),
    ])
    .await;
    let project = tempfile::tempdir().unwrap();
    let state = tempfile::tempdir().unwrap();
    let host = host(port, project.path(), state.path(), Mode::Auto);
    host.run(
        "Crea a.txt",
        &mut |_| {},
        &mut |_, _| panic!("auto never asks"),
        &Default::default(),
    )
    .await
    .unwrap();
    assert_eq!(
        std::fs::read_to_string(project.path().join("a.txt")).unwrap(),
        "hola"
    );
}

#[tokio::test]
async fn a_small_context_window_drops_the_oldest_turns_but_keeps_the_stored_history() {
    let (port, bodies) = fake(vec![answer("uno"), answer("dos"), answer("tres")]).await;
    let project = tempfile::tempdir().unwrap();
    let state = tempfile::tempdir().unwrap();
    let host = Host::open(HostConfig {
        db: state.path().join("db"),
        root: project.path().to_owned(),
        provider: json!({"base_url": format!("http://127.0.0.1:{port}/v1"), "api_key": "fake"}),
        model: "fake-model".into(),
        system: Some("Eres un agente de código.".into()),
        agent: "bee".into(),
        session: "s1".into(),
        max_turns: 6,
        allowed_programs: vec![],
        mode: Mode::Plan,
        // The tool schemas alone take a good part of this; each prompt below takes ~1800 tokens.
        context_window: Some(4000),
        max_tool_calls: 50,
        extra_tools: vec![],
        store: None,
        budget: None,
        allowed_tools: None,
        web: None,
    })
    .unwrap();
    let filler = |marker: &str| format!("{marker} {}", "palabra distinta numero ".repeat(600));
    for marker in ["PRIMERO", "SEGUNDO", "TERCERO"] {
        host.run(
            &filler(marker),
            &mut |_| {},
            &mut |_, _| false,
            &Default::default(),
        )
        .await
        .unwrap();
    }
    let stored = host.messages().await.unwrap();
    assert!(
        stored
            .iter()
            .any(|m| m["content"].as_str().is_some_and(|c| c.contains("PRIMERO"))),
        "dropping only shapes the request; the stored history keeps every turn"
    );
    let bodies = bodies.lock().unwrap();
    assert!(bodies[0].contains("PRIMERO"));
    assert!(bodies[1].contains("PRIMERO") || bodies[1].contains("SEGUNDO"));
    assert!(
        bodies[2].contains("TERCERO"),
        "the active turn is always kept"
    );
    assert!(
        !bodies[2].contains("PRIMERO"),
        "the oldest turn no longer fits the window and is dropped"
    );
}

/// A page server for `web_fetch`, so the test never leaves the machine.
async fn page_server() -> u16 {
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let port = listener.local_addr().unwrap().port();
    tokio::spawn(async move {
        loop {
            let (mut socket, _) = listener.accept().await.unwrap();
            let _ = read_request(&mut socket).await;
            let body = "<html><body>contenido-publico-77</body></html>";
            let reply = format!(
                "HTTP/1.1 200 OK\r\ncontent-type: text/html\r\ncontent-length: {}\r\nconnection: close\r\n\r\n{body}",
                body.len()
            );
            let _ = socket.write_all(reply.as_bytes()).await;
        }
    });
    port
}

fn web_host(port: u16, project: &Path, state: &Path, web: Option<Value>) -> Host {
    Host::open(HostConfig {
        db: state.join("db"),
        root: project.to_owned(),
        provider: json!({"base_url": format!("http://127.0.0.1:{port}/v1"), "api_key": "fake"}),
        model: "fake-model".into(),
        system: None,
        agent: "bee".into(),
        session: "s1".into(),
        max_turns: 6,
        allowed_programs: vec![],
        mode: Mode::Plan,
        context_window: None,
        max_tool_calls: 50,
        extra_tools: vec![],
        store: None,
        budget: None,
        allowed_tools: None,
        web,
    })
    .unwrap()
}

#[tokio::test]
async fn web_fetch_reads_a_page_and_never_asks_even_in_plan_mode() {
    let page = page_server().await;
    let (port, bodies) = fake(vec![
        tool_call(
            "web_fetch",
            json!({"url": format!("http://127.0.0.1:{page}/doc")}),
        ),
        answer("leído"),
    ])
    .await;
    let project = tempfile::tempdir().unwrap();
    let state = tempfile::tempdir().unwrap();
    // Loopback is private: reaching the test server needs the explicit opt-in.
    let host = web_host(
        port,
        project.path(),
        state.path(),
        Some(json!({"allow_private_hosts": true})),
    );
    let mut events = vec![];
    host.run(
        "lee la página",
        &mut |e| events.push(e),
        &mut |_, _| panic!("a read never asks"),
        &Default::default(),
    )
    .await
    .unwrap();
    assert!(
        events.contains(&Event::ToolDone {
            name: "web_fetch".into(),
            ok: true
        }),
        "{events:?}"
    );
    assert!(bodies.lock().unwrap()[1].contains("contenido-publico-77"));
}

#[tokio::test]
async fn by_default_a_model_supplied_url_cannot_reach_loopback_or_the_lan() {
    let page = page_server().await;
    let (port, bodies) = fake(vec![
        tool_call(
            "web_fetch",
            json!({"url": format!("http://127.0.0.1:{page}/doc")}),
        ),
        answer("no pude"),
    ])
    .await;
    let project = tempfile::tempdir().unwrap();
    let state = tempfile::tempdir().unwrap();
    let host = web_host(port, project.path(), state.path(), Some(json!({})));
    host.run(
        "lee la página",
        &mut |_| {},
        &mut |_, _| false,
        &Default::default(),
    )
    .await
    .unwrap();
    assert!(
        !bodies.lock().unwrap()[1].contains("contenido-publico-77"),
        "the private host must stay unreachable"
    );
}

#[tokio::test]
async fn without_a_web_policy_the_web_tools_do_not_exist() {
    let (port, bodies) = fake(vec![answer("hola")]).await;
    let project = tempfile::tempdir().unwrap();
    let state = tempfile::tempdir().unwrap();
    let host = web_host(port, project.path(), state.path(), None);
    host.run("hola", &mut |_| {}, &mut |_, _| false, &Default::default())
        .await
        .unwrap();
    assert!(!bodies.lock().unwrap()[0].contains("web_fetch"));
}

#[tokio::test]
async fn a_run_stops_at_its_budget_and_reports_what_it_used() {
    use hivecode_host::{Budget, BudgetLimits, budget_snapshot, open_budget, open_store};
    let (port, bodies) = fake(vec![
        tool_call("fs_read", json!({"path": "a.txt"})),
        tool_call("fs_read", json!({"path": "b.txt"})),
        answer("no llega"),
    ])
    .await;
    let project = tempfile::tempdir().unwrap();
    std::fs::write(project.path().join("a.txt"), "x").unwrap();
    std::fs::write(project.path().join("b.txt"), "y").unwrap();
    let state = tempfile::tempdir().unwrap();
    let store = open_store(&state.path().join("db")).unwrap();
    open_budget(
        &store,
        "run",
        &BudgetLimits {
            max_model_calls: 2,
            ..Default::default()
        },
    )
    .unwrap();
    let mut host_config = |store| HostConfig {
        db: state.path().join("db"),
        root: project.path().to_owned(),
        provider: json!({"base_url": format!("http://127.0.0.1:{port}/v1"), "api_key": "fake"}),
        model: "fake-model".into(),
        system: None,
        agent: "bee".into(),
        session: "s1".into(),
        max_turns: 6,
        allowed_programs: vec![],
        mode: Mode::Plan,
        context_window: None,
        max_tool_calls: 50,
        extra_tools: vec![],
        store: Some(store),
        budget: Some(Budget {
            objective_id: "run".into(),
            depth: 0,
        }),
        allowed_tools: None,
        web: None,
    };
    let host = Host::open(host_config(store.clone())).unwrap();
    let error = host
        .run("lee", &mut |_| {}, &mut |_, _| false, &Default::default())
        .await
        .unwrap_err()
        .to_string();
    assert!(error.contains("OBJECTIVE_LIMIT"), "{error}");
    assert_eq!(
        bodies.lock().unwrap().len(),
        2,
        "the third call was never made"
    );
    assert_eq!(budget_snapshot(&store, "run").unwrap()["model_calls"], 2);
    assert!(
        bodies.lock().unwrap()[1].contains("Recursos de la corrida"),
        "the model sees what it has used"
    );
    let _ = &mut host_config;
}

#[test]
fn the_resource_note_reports_use_and_warns_near_a_limit() {
    use hivecode_host::resource_note;
    use std::time::Duration;
    let snapshot = |model_calls: u64| {
        json!({
            "policy": {"max_model_calls": 100, "max_tool_calls": 2000,
                       "max_total_output_tokens": 1_000_000, "max_run_ms": null},
            "deadline_unix_ms": null,
            "model_calls": model_calls, "tool_calls": 10, "output_tokens": 5000,
        })
    };
    let calm = resource_note(&snapshot(10), Duration::from_secs(185));
    assert!(calm.contains("3 min transcurridos"), "{calm}");
    assert!(calm.contains("llamadas al modelo 10/100"), "{calm}");
    assert!(!calm.contains("Cerca del límite"), "{calm}");
    let tight = resource_note(&snapshot(85), Duration::from_secs(0));
    assert!(
        tight.contains("Cerca del límite de llamadas al modelo"),
        "{tight}"
    );
}

#[tokio::test]
async fn a_provider_that_is_still_loading_the_model_is_waited_for_not_failed() {
    let loading =
        "HTTP/1.1 503 Service Unavailable\r\ncontent-length: 0\r\nconnection: close\r\n\r\n";
    let (port, bodies) = fake(vec![loading.to_owned(), answer("ya cargó")]).await;
    let project = tempfile::tempdir().unwrap();
    let state = tempfile::tempdir().unwrap();
    let host = host(port, project.path(), state.path(), Mode::Plan);
    let mut waiting = 0;
    let reply = host
        .run(
            "hola",
            &mut |e| {
                if matches!(e, Event::Waiting { .. }) {
                    waiting += 1;
                }
            },
            &mut |_, _| false,
            &Default::default(),
        )
        .await
        .unwrap();
    assert_eq!(reply, "ya cargó");
    assert_eq!(waiting, 1, "the person is told the host is waiting");
    assert_eq!(
        bodies.lock().unwrap().len(),
        2,
        "the same request was sent again"
    );
}

#[tokio::test]
async fn an_attached_image_reaches_the_model_once_and_only_on_the_next_turn() {
    // A 1x1 PNG.
    let png = "iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAYAAAAfFcSJAAAADUlEQVR4nGP4z8DwHwAFAAH/q842iQAAAABJRU5ErkJggg==";
    let (port, bodies) = fake(vec![answer("veo un pixel"), answer("sin imagen")]).await;
    let project = tempfile::tempdir().unwrap();
    let state = tempfile::tempdir().unwrap();
    let host = host(port, project.path(), state.path(), Mode::Plan);
    host.attach(vec![
        json!({"kind": "image", "media_type": "image/png", "data": png}),
    ]);
    let first = host
        .run(
            "qué ves",
            &mut |_| {},
            &mut |_, _| false,
            &Default::default(),
        )
        .await
        .unwrap();
    assert_eq!(first, "veo un pixel");
    let second = host
        .run(
            "y ahora",
            &mut |_| {},
            &mut |_, _| false,
            &Default::default(),
        )
        .await
        .unwrap();
    assert_eq!(second, "sin imagen");
    let bodies = bodies.lock().unwrap();
    assert!(
        bodies[0].contains("image_url") && bodies[0].contains("data:image/png;base64,"),
        "the first request carries the image: {}",
        &bodies[0][..bodies[0].len().min(400)]
    );
    assert!(
        bodies[1].contains("data:image/png;base64,"),
        "the conversation keeps the image the person sent"
    );
}
