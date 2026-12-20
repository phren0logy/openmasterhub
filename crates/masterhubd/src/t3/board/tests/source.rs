use super::*;
use masterhub_sessions::{Accepted, Connection, MAX_SESSIONS, Method, Registry, State as Status, TREE_VERSION};

fn publish(board: &Board) -> Registry {
    let (instance, sessions) = board.source().unwrap();
    let owner = Connection(42);
    let mut registry = Registry::default();
    let registration = Method::RegisterSessionSource { version: TREE_VERSION, provider: "t3".into(), instance, label: "T3".into() };
    let Accepted::Registered { lease, .. } = registry.apply(owner, registration).unwrap() else { panic!() };
    registry.apply(owner, Method::ReplaceSessionTree { lease, revision: 1, sessions, visits: vec![] }).unwrap();
    assert!(registry.recent().is_empty());
    registry
}

#[test]
fn publishes_only_thread_metadata_and_keeps_pr_and_history_local() {
    let mut board = Board::default();
    let mut row = thread("task:%3A", "running");
    row["pendingRuntimeRequest"] = json!({"requestId":"ask:1","id":"fallback","prompt":"private","options":["secret"]});
    row["latestVisibleMessage"] = json!("transcript");
    row["providerInstanceId"] = json!("private-provider");
    row["pullRequests"] = json!([pr("failing")]);
    load(&mut board, vec![row.clone()]);
    key(&mut board, 2);
    let history = board.history.clone();
    let registry = publish(&board);
    assert!(registry.needs_attention(true));
    assert_eq!(registry.rows().count(), 1);
    let item = registry.rows().next().unwrap();
    assert_eq!(item.instance, "env");
    let session = item.session;
    assert_eq!(session.id, "task:%3A");
    assert_eq!(session.title, "Title task:%3A");
    assert_eq!(session.state, Status::Waiting);
    assert_eq!(serde_json::to_value(session).unwrap().as_object().unwrap().len(), 3);
    let wire = serde_json::to_string(session).unwrap();
    for private in ["private", "secret", "transcript", "fallback", "t3code", "github", "example", "Alpha", "2026"] {
        assert!(!wire.contains(private));
    }
    assert_eq!(board.source_link(&session.id).as_deref(), Some("t3code://threads/env/task%3A%253A"));
    assert!(board.source_link("pr/github.com/team/example/7").is_none());
    assert_eq!(board.history, history);
    assert_eq!(board.mode, Mode::Pulls);
    assert!(matches!(key(&mut board, 5), Action::Open { id, .. } if id.starts_with("pr/")));

    row["pendingRuntimeRequest"] = json!({"id":7});
    row["latestRunId"] = json!("run:2");
    row["title"] = json!("Changed");
    load(&mut board, vec![thread("other", "failed"), row]);
    let (_, rows) = board.source().unwrap();
    let next = rows.iter().find(|s| s.id == session.id).unwrap();
    assert_eq!(next.title, "Changed");
}

#[test]
fn only_human_input_requests_attention() {
    let mut board = Board::default();
    let mut blocked = thread("blocked", "waiting");
    blocked["blockedOnThreadWait"] = json!(true);
    load(
        &mut board,
        vec![
            blocked,
            thread("busy", "waiting"),
            thread("stop", "cancelled"),
            thread("done", "completed"),
            thread("fail", "failed"),
        ],
    );
    let registry = publish(&board);
    assert!(!registry.needs_attention(true));
    let states: BTreeMap<_, _> = registry.rows().map(|r| (r.session.id.as_str(), r.session.state)).collect();
    assert_eq!(states["busy"], Status::Running);
    assert_eq!(states["blocked"], Status::Blocked);
    assert_eq!(states["stop"], Status::Idle);
    assert_eq!(states["done"], Status::Completed);
    assert_eq!(states["fail"], Status::Failed);
    let mut plan = thread("plan", "completed");
    plan["hasActionableProposedPlan"] = json!(true);
    load(&mut board, vec![plan]);
    let registry = publish(&board);
    assert!(registry.needs_attention(true));
}

#[test]
fn only_live_validated_links_in_one_environment_are_routable() {
    let mut board = Board::default();
    assert!(board.source().is_none());
    load(&mut board, vec![thread("a", "idle"), thread("b", "idle")]);
    board.feed.environment = None;
    assert_eq!(board.source().unwrap().0, "env");
    for bad in ["https://example.com", "t3code://threads/env/a", "t3code://threads/other/b"] {
        board.feed.entries[1].link = bad.into();
        assert!(board.source().is_none());
        assert!(board.source_link("b").is_none());
    }
    board.update(Feed::parse(&snapshot(vec![thread("a", "idle")]), "other", 0), None);
    assert_eq!(board.source().unwrap().0, "other");
    assert_eq!(board.source_link("a").as_deref(), Some("t3code://threads/other/a"));
    board.update(None, None);
    assert!(board.source().is_none() && board.source_link("a").is_none());
    load(&mut board, vec![]);
    assert_eq!(publish(&board).rows().count(), 0);
    assert!(board.source_link("a").is_none());
}

fn child(id: &str, parent: &str) -> Value {
    let mut row = thread(id, "running");
    row["lineage"] = json!({"relationshipToParent":"subagent","parentThreadId":parent});
    row
}

#[test]
fn only_valid_lineage_is_published_and_settled_threads_are_excluded() {
    let mut board = Board::default();
    let mut fork = child("fork", "root");
    fork["lineage"]["relationshipToParent"] = json!("fork");
    let mut settled = child("old", "root");
    settled["settledAt"] = json!("today");
    load(
        &mut board,
        vec![
            child("a", "b"),
            child("b", "a"),
            child("self", "self"),
            child("orphan", "gone"),
            child("leaf", "root"),
            thread("root", "idle"),
            settled,
            fork,
        ],
    );
    let registry = publish(&board);
    assert_eq!(registry.rows().count(), 7);
    let leaf = registry.rows().find(|r| r.session.id == "leaf").unwrap();
    assert_eq!(leaf.parent_id, Some("root"));
    assert_eq!(leaf.project_id, Some(digest("p").as_str()));
    assert_eq!(leaf.depth, 1);
    assert_eq!(leaf.activity, Some("Working"));
    assert!(registry.rows().filter(|r| matches!(r.session.id.as_str(), "fork" | "orphan" | "self")).all(|r| r.parent_id.is_none()));
    assert!(board.source_link("old").is_none());
    assert!(board.source_link("leaf").is_some());
}

#[test]
fn truncation_cannot_leave_dangling_routes() {
    let mut board = Board::default();
    let mut rows = vec![child("first", "last"), thread("first", "idle")];
    rows.extend((1..MAX_SESSIONS).map(|i| thread(&format!("task{i}"), "running")));
    rows.push(thread("last", "idle"));
    load(&mut board, rows);
    let registry = publish(&board);
    assert_eq!(registry.rows().count(), MAX_SESSIONS);
    assert!(board.source_link("last").is_none());
    assert!(board.source_link("first").is_some());
}

#[test]
fn utf8_limits_and_long_ids_survive_companion_round_trip() {
    let mut board = Board::default();
    let long = "x".repeat(129);
    let mut root = thread(&long, "idle");
    root["title"] = json!(format!("a\u{0000}{}", "🙂".repeat(100)));
    root["projectId"] = json!("/private/path");
    root["latestRunId"] = json!({"text":"secret"});
    let mut leaf = child("leaf", &long);
    leaf["title"] = json!(" \u{0001} ");
    let mut link = thread("link", "idle");
    link["title"] = json!("Open https://private.example");
    let feed = Feed::parse(&snapshot(vec![root, leaf, link]), &long, 0).unwrap();
    board.update(Some(serde_json::from_value(serde_json::to_value(feed).unwrap()).unwrap()), None);
    let registry = publish(&board);
    let rows: BTreeMap<_, _> = registry.rows().map(|r| (r.session.id.as_str(), r.session)).collect();
    let id = *rows.keys().find(|id| id.starts_with('~')).unwrap();
    assert!(id.len() <= 128);
    assert_eq!(rows["leaf"].title, "T3 Code");
    assert_eq!(rows["link"].title, "T3 Code");
    assert!(rows[id].title.len() <= 256 && rows[id].title.ends_with('🙂'));
    assert_eq!(board.source_link(id), Some(format!("t3code://threads/{long}/{long}")));
}
