use hivecode_store::{MAX_PATCH_BYTES, RunDoc, Store};

fn run(id: &str) -> RunDoc {
    RunDoc {
        id: id.into(),
        project: "/p".into(),
        objective: format!("tarea {id}"),
        status: "completed".into(),
        ..Default::default()
    }
}

#[test]
fn runs_survive_reopening_and_come_back_newest_first() {
    let dir = tempfile::tempdir().unwrap();
    {
        let store = Store::open(dir.path()).unwrap();
        for id in ["run-001-a", "run-002-b", "run-003-c"] {
            store.record_run(&run(id)).unwrap();
        }
    }
    let store = Store::open(dir.path()).unwrap();
    let ids: Vec<String> = store.runs(10).unwrap().into_iter().map(|r| r.id).collect();
    assert_eq!(ids, ["run-003-c", "run-002-b", "run-001-a"]);
    assert_eq!(store.runs(2).unwrap().len(), 2);
    assert_eq!(
        store.run("run-002-b").unwrap().unwrap().objective,
        "tarea run-002-b"
    );
    assert!(store.run("nope").unwrap().is_none());
}

#[test]
fn a_patch_is_kept_for_rollback_unless_empty_or_too_big() {
    let dir = tempfile::tempdir().unwrap();
    let store = Store::open(dir.path()).unwrap();
    store.record_run(&run("r1")).unwrap();
    assert!(store.save_patch("r1", "/p", "diff --git a b\n").unwrap());
    assert_eq!(store.patch("r1").unwrap().unwrap().diff, "diff --git a b\n");
    assert!(
        !store.save_patch("r2", "/p", "   \n").unwrap(),
        "nothing to undo"
    );
    assert!(
        !store
            .save_patch("r3", "/p", &"x".repeat(MAX_PATCH_BYTES + 1))
            .unwrap(),
        "too big to keep"
    );
    assert!(store.patch("r3").unwrap().is_none());
    store.mark_rolled_back("r1").unwrap();
    assert!(store.run("r1").unwrap().unwrap().rolled_back);
    assert!(store.mark_rolled_back("nope").is_err());
}

#[test]
fn the_sdk_sessions_share_the_same_database() {
    let dir = tempfile::tempdir().unwrap();
    let store = Store::open(dir.path()).unwrap();
    store.record_run(&run("r")).unwrap();
    // The SDK store is usable beside hivecode's own collections.
    let sessions = store.sessions();
    let guard = sessions.lock().unwrap();
    assert!(guard.as_ref().is_some());
}
