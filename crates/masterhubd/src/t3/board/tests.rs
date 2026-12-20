use super::*;
use serde_json::json;

fn thread(id: &str, status: &str) -> Value {
    json!({"id":id,"title":format!("Title {id}"),"projectId":"p","status":status,"latestRunId":"1","providerInstanceId":"codex","updatedAt":"2026-01-01T00:00:00Z"})
}
fn snapshot(rows: Vec<Value>) -> Value {
    json!({"schemaVersion":2,"projects":[{"id":"p","title":"Alpha"},{"id":"q","title":"Beta"}],"threads":rows})
}
fn load(board: &mut Board, rows: Vec<Value>) {
    board.update(Feed::parse(&snapshot(rows), "env", 0), None);
    assert!(board.online);
}
fn key(board: &mut Board, index: u8) -> Action {
    board.input("key", index, "down", None)
}
fn dial(board: &mut Board, event: &str) -> Action {
    board.input("dial", 0, event, None)
}
fn open(id: &str) -> Action {
    Action::Open { link: format!("t3code://threads/env/{id}"), id: id.into() }
}
fn pr(state: &str) -> Value {
    json!({"host":"github.com","repository":"team/example","number":7,"snapshot":{"state":"open","checksState":state,"syncedAt":"2026-01-01T01:00:00Z"}})
}

#[test]
fn filters_hidden_or_invalid_threads_and_escapes_links() {
    let mut hidden = thread("hidden", "failed");
    hidden["archivedAt"] = json!("today");
    let mut snoozed = thread("later", "running");
    snoozed["snoozedUntil"] = json!("2030-01-01T00:00:00Z");
    let data = snapshot(vec![thread("bad/id", "running"), thread("task:%3A", "completed"), hidden, snoozed]);
    assert!(Feed::parse(&data, "invalid?url", 0).is_none());
    assert!(Feed::parse(&json!({}), "env", 0).is_none());
    let feed = Feed::parse(&data, "env", 0).unwrap();
    assert_eq!(feed.entries.len(), 1);
    assert_eq!(feed.entries[0].link, "t3code://threads/env/task%3A%253A");
}

#[test]
fn smart_return_prioritizes_pending_then_failure_then_completion() {
    let mut board = Board::default();
    let mut waiting = thread("request", "waiting");
    waiting["pendingRuntimeRequest"] = json!({"id":"1"});
    load(&mut board, vec![thread("job", "running")]);
    load(&mut board, vec![thread("job", "completed"), thread("error", "failed"), waiting.clone()]);
    assert_eq!(key(&mut board, 10), open("request"));
    board.acknowledge("request", None);
    assert_eq!(key(&mut board, 10), open("error"));
    board.acknowledge("error", None);
    assert_eq!(key(&mut board, 10), open("job"));
    waiting["pendingRuntimeRequest"]["id"] = json!("2");
    load(&mut board, vec![waiting]);
    assert_eq!(key(&mut board, 10), open("request"));
    load(&mut board, vec![thread("request", "running")]);
    assert_eq!(key(&mut board, 10), Action::Ignore);
}

#[test]
fn away_survives_restart_without_storing_titles_or_links() {
    let dir = std::env::temp_dir().join(format!("omh-radar-{}", std::process::id()));
    let file = dir.join("history.json");
    let path = Some(file.as_path());
    let mut board = Board::default();
    load(&mut board, vec![thread("secret-title", "running")]);
    board.input("key", 11, "down", path);
    let saved = std::fs::read_to_string(&file).unwrap();
    assert!(!saved.contains("secret-title") && !saved.contains("t3code"));
    let mut restored = Board::new(path);
    assert!(restored.history.away);
    load(&mut restored, vec![thread("secret-title", "completed")]);
    restored.input("key", 11, "down", path);
    assert_eq!(restored.mode, Mode::CatchUp);
    assert_eq!(key(&mut restored, 5), open("secret-title"));
    restored.acknowledge("secret-title", path);
    let mut again = Board::new(path);
    load(&mut again, vec![thread("secret-title", "completed")]);
    assert_eq!(key(&mut again, 10), Action::Ignore);
    std::fs::write(&file, b"{").unwrap();
    assert_eq!(History::load(path), History::default());
    std::fs::remove_dir_all(dir).unwrap();
}

#[test]
fn project_filter_wraps_and_thread_identity_survives_reordering() {
    let mut board = Board::default();
    let mut other = thread("two", "running");
    other["projectId"] = json!("q");
    load(&mut board, vec![thread("one", "running"), other.clone()]);
    board.input("roller", 0, "toward", None);
    assert_eq!(board.project.as_deref(), Some("q"));
    board.input("roller", 1, "away", None);
    assert_eq!(dial(&mut board, "down"), open("two"));
    board.input("roller", 0, "away", None);
    assert!(board.project.is_none());
    dial(&mut board, "cw");
    load(&mut board, vec![thread("urgent", "failed"), other, thread("one", "running")]);
    assert_eq!(dial(&mut board, "down"), open("one"));
    dial(&mut board, "cw");
    assert_eq!(dial(&mut board, "down"), open("urgent"));
    board.input("roller", 0, "away", None);
    load(&mut board, vec![]);
    assert!(board.project.is_none());
    assert_eq!(key(&mut board, 5), Action::Ignore);
}

#[test]
fn pages_map_to_five_visible_keys_and_ignore_blanks() {
    let mut board = Board::default();
    load(&mut board, (0..12).map(|index| thread(&format!("job{index}"), "running")).collect());
    key(&mut board, 13);
    assert_eq!(key(&mut board, 6), open("job11"));
    assert_eq!(key(&mut board, 7), Action::Ignore);
    key(&mut board, 14);
    assert_eq!(key(&mut board, 9), open("job4"));
    dial(&mut board, "ccw");
    assert_eq!(dial(&mut board, "down"), open("job11"));
    assert_eq!(board.input("key", 5, "up", None), Action::Ignore);
}

#[test]
fn tree_drills_down_and_recovers_when_a_parent_disappears() {
    let mut board = Board::default();
    let root = thread("root", "running");
    let mut child = thread("child", "waiting");
    child["lineage"] = json!({"relationshipToParent":"subagent","parentThreadId":"root"});
    let mut leaf = thread("leaf", "completed");
    leaf["lineage"] = json!({"relationshipToParent":"subagent","parentThreadId":"child"});
    load(&mut board, vec![root, child.clone(), leaf.clone()]);
    key(&mut board, 4);
    assert_eq!(board.rows.len(), 1);
    key(&mut board, 5);
    assert_eq!(dial(&mut board, "down"), open("root"));
    key(&mut board, 5);
    assert_eq!(key(&mut board, 5), open("leaf"));
    key(&mut board, 12);
    assert_eq!(board.path, ["root"]);
    load(&mut board, vec![child, leaf]);
    assert!(board.path.is_empty());
    assert_eq!(board.rows.len(), 1);
}

#[test]
fn pr_check_review_and_merge_dimensions_are_independent() {
    for (checks, review, merge, draft, expected) in [
        ("passing", "approved", "mergeable", false, State::Approved),
        ("passing", "changes-requested", "mergeable", false, State::Changes),
        ("passing", "approved", "conflicting", false, State::Conflict),
        ("passing", "approved", "mergeable", true, State::Idle),
        ("pending", "none", "unknown", false, State::Running),
        ("pending", "review-required", "unknown", false, State::Blocked),
        ("failing", "approved", "mergeable", false, State::Failed),
    ] {
        let (state, _, _) = pr_state(&json!({"checksState":checks,"reviewDecision":review,"mergeability":merge,"isDraft":draft}));
        assert_eq!(state, expected);
    }
    assert_ne!(pr_state(&json!({"checksState":"passing"})).1, "Ready*");
}

#[test]
fn duplicate_pr_uses_latest_snapshot_and_drops_resolved_events() {
    let mut board = Board::default();
    let mut old = thread("old", "running");
    old["pullRequests"] = json!([pr("failing")]);
    let mut new = thread("new", "running");
    new["pullRequests"] = json!([pr("passing")]);
    new["pullRequests"][0]["snapshot"]["syncedAt"] = json!("2026-01-02T00:00:00Z");
    load(&mut board, vec![old.clone()]);
    key(&mut board, 2);
    load(&mut board, vec![old.clone(), new.clone()]);
    assert_eq!(board.rows.len(), 1);
    assert_eq!(board.feed.entries[board.rows[0]].state, State::Passed);
    assert!(matches!(key(&mut board,10),Action::Open{link,..} if link.ends_with("/new")));
    new["pullRequests"][0]["snapshot"]["state"] = json!("merged");
    load(&mut board, vec![new, old]);
    assert!(board.rows.is_empty());
    assert_eq!(key(&mut board, 10), Action::Ignore);
}

#[test]
fn empty_and_offline_snapshots_preserve_pending_work_without_panics() {
    let mut board = Board::default();
    board.update(None, None);
    for index in 0..15 {
        key(&mut board, index);
    }
    for event in ["cw", "ccw", "down", "up"] {
        dial(&mut board, event);
    }
    load(&mut board, vec![thread("job", "failed")]);
    board.update(None, None);
    assert_eq!(key(&mut board, 10), Action::Ignore);
    assert_eq!(key(&mut board, 5), Action::Ignore);
    assert!(matches!(board.display(TARGET_DIAL),Some(LiveData::Card{caption,..}) if caption=="T3 offline"));
}

#[test]
fn radar_separates_input_from_blocked_work_and_excludes_settled_jobs() {
    let mut board = Board::default();
    let mut waiting = thread("decision", "running");
    waiting["hasActionableProposedPlan"] = true.into();
    let mut blocked = thread("parent", "waiting");
    blocked["blockedOnThreadWait"] = true.into();
    let mut settled = thread("old", "completed");
    settled["settledAt"] = "2026-01-01T00:00:00Z".into();
    load(
        &mut board,
        vec![waiting, blocked, settled, thread("job", "running"), thread("end", "completed"), thread("broken", "failed")],
    );
    assert!(matches!(board.display(TARGET_DIAL), Some(LiveData::Radar { counts: [1, 1, 1, 2], .. })));
    assert_eq!(board.rows.len(), 5);
}

#[test]
fn away_starts_a_new_window_and_skips_resolved_items() {
    let mut board = Board::default();
    let before = thread("before", "failed");
    load(&mut board, vec![before.clone()]);
    assert_eq!(key(&mut board, 10), open("before"));
    key(&mut board, 11);
    load(&mut board, vec![before.clone(), thread("during", "failed")]);
    load(&mut board, vec![before, thread("during", "running"), thread("finished", "completed")]);
    key(&mut board, 11);
    assert_eq!(board.rows.len(), 1);
    assert_eq!(key(&mut board, 10), open("finished"));
    load(&mut board, vec![]);
    assert!(board.rows.is_empty());
    load(&mut board, vec![thread("later", "completed")]);
    assert_eq!(key(&mut board, 10), open("later"));
}

#[test]
fn newest_event_and_most_urgent_event_can_differ() {
    let mut board = Board::default();
    load(&mut board, vec![]);
    let mut newer = thread("fresh", "completed");
    newer["updatedAt"] = "2026-01-02T00:00:00Z".into();
    load(&mut board, vec![thread("urgent", "failed"), newer]);
    key(&mut board, 3);
    assert_eq!(key(&mut board, 5), open("fresh"));
    assert_eq!(key(&mut board, 10), open("urgent"));
}

#[test]
fn stale_delegates_and_forks_do_not_expand_the_tree() {
    let mut board = Board::default();
    let mut old = thread("old", "completed");
    old["settledAt"] = "2026-01-01T00:01:00Z".into();
    old["lineage"] = json!({"parentThreadId":"root","relationshipToParent":"subagent"});
    let mut recent = old.clone();
    recent["id"] = "recent".into();
    recent["updatedAt"] = "2026-01-03T11:00:00Z".into();
    let mut fork = thread("fork", "running");
    fork["lineage"] = json!({"parentThreadId":"root","relationshipToParent":"fork"});
    let data = snapshot(vec![thread("root", "running"), old, recent, fork]);
    board.update(Feed::parse(&data, "env", timestamp(&json!("2026-01-03T12:00:00Z"))), None);
    assert_eq!(board.rows.len(), 2);
    key(&mut board, 4);
    key(&mut board, 5);
    assert_eq!(board.rows.len(), 1);
    assert_eq!(key(&mut board, 5), open("recent"));
}

#[test]
fn randomized_navigation_stays_in_bounds_across_feed_changes() {
    let mut board = Board::default();
    let mut seed = 19_u64;
    for tick in 0..2000 {
        seed = seed.wrapping_mul(6364136223846793005).wrapping_add(1);
        let index = (seed >> 32) as u8;
        if tick % 17 == 0 {
            load(&mut board, (0..index % 22).map(|id| thread(&format!("agent{id}"), "running")).collect());
        }
        match index % 4 {
            0 => {
                key(&mut board, (seed % 15) as u8);
            }
            1 => {
                dial(&mut board, if seed & 1 == 0 { "cw" } else { "ccw" });
            }
            2 => {
                board.input("roller", (seed % 2) as u8, "toward", None);
            }
            _ => {
                dial(&mut board, "down");
            }
        }
        assert_eq!(board.tiles.len(), 15);
        assert!(board.rows.is_empty() || board.cursor() < board.rows.len());
        assert!(board.rows.iter().all(|index| *index < board.feed.entries.len()));
    }
}

#[test]
fn history_survives_empty_feed_and_expires_after_a_week() {
    let mut board = Board::default();
    load(&mut board, vec![thread("old", "failed")]);
    board.acknowledge("old", None);
    load(&mut board, vec![]);
    load(&mut board, vec![thread("old", "failed")]);
    assert_eq!(key(&mut board, 10), Action::Ignore);
    board.history.update(&Feed::default(), 1000);
    board.history.update(&Feed::default(), 1000 + 7 * 86_400_000);
    assert!(board.history.observations.is_empty());
}

#[test]
fn activity_survives_restart_and_caps_bursts() {
    let mut log=Activity::default();
    for n in 0..520 {
        let mut row=thread("private-session","failed");
        row["latestRunId"]=json!(n);
        let feed=Feed::parse(&snapshot(vec![row]),"env",n).unwrap();
        assert!(log.observe(&feed,n));
        assert!(!log.observe(&feed,n));
        if n==20 {
            let bytes=serde_json::to_string(&log).unwrap();
            assert!(!bytes.contains("private-session") && !bytes.contains("t3code"));
            log=serde_json::from_str(&bytes).unwrap();
            assert!(!log.observe(&feed,n));
        }
    }
    assert_eq!(log.changes.len(),512);
    assert_eq!(log.changes.front().unwrap().0,8);
    assert_eq!(log.changes.back().unwrap().0,519);
}

mod source;

#[test]
fn catch_up_opens_newest_and_steps_one_at_a_time_without_reading() {
    let mut b = Board::default();
    load(&mut b, vec![]);
    let mut fresh = thread("new:1", "completed");
    fresh["updatedAt"] = json!("2026-01-02T00:00:00Z");
    load(&mut b, vec![thread("old", "failed"), fresh]);
    key(&mut b, 3);
    b.input("key", 3, "up", None);
    assert_eq!(b.take_preview(Instant::now()).as_deref(), Some("t3code://threads/env/new%3A1"));
    assert!(b.take_preview(Instant::now()).is_none());
    key(&mut b, 14);
    assert_eq!(b.take_preview(Instant::now()).as_deref(), Some("t3code://threads/env/old"));
    key(&mut b, 13);
    assert_eq!(b.take_preview(Instant::now()).as_deref(), Some("t3code://threads/env/new%3A1"));
    assert_eq!(b.rows.len(), 2);
    assert!(matches!(dial(&mut b, "down"), Action::Open { id, .. } if id == "new:1"));
    b.acknowledge("new:1", None);
    assert_eq!(b.rows.len(), 1);
    assert!(b.preview_deadline().is_none());
}

#[test]
fn catch_up_coalesces_turns_and_cancels_stale_navigation() {
    let mut b = Board::default();
    let rows = vec![thread("a", "failed"), thread("b", "failed"), thread("c", "failed")];
    load(&mut b, rows.clone());
    key(&mut b, 3);
    dial(&mut b, "cw");
    b.input("roller", 1, "away", None);
    let deadline = b.preview_deadline().unwrap();
    assert!(b.take_preview(deadline - Duration::from_millis(1)).is_none());
    assert_eq!(b.take_preview(deadline).as_deref(), Some("t3code://threads/env/c"));
    dial(&mut b, "ccw");
    key(&mut b, 1);
    assert!(b.preview_deadline().is_none());
    dial(&mut b, "cw");
    assert!(b.preview_deadline().is_none());
    key(&mut b, 3);
    b.update(Feed::parse(&snapshot(rows.clone()), "other", 0), None);
    assert!(b.preview_deadline().is_none());
    key(&mut b, 3);
    b.update(None, None);
    load(&mut b, rows);
    assert!(b.preview_deadline().is_none());
    key(&mut b, 3);
    load(&mut b, vec![]);
    assert!(b.preview_deadline().is_none());
    key(&mut b, 3);
    assert!(b.preview_deadline().is_none());
}

#[test]
fn catch_up_opens_the_publishing_thread_for_a_pr() {
    let mut b = Board::default();
    load(&mut b, vec![]);
    let mut row = thread("publisher", "running");
    row["pullRequests"] = json!([pr("failing")]);
    load(&mut b, vec![row]);
    key(&mut b, 3);
    assert_eq!(b.take_preview(Instant::now()).as_deref(), Some("t3code://threads/env/publisher"));
    assert_eq!(b.rows.len(), 1);
}

#[test]
fn recent_merges_are_browse_only_and_expire_by_merge_time() {
    let mut board = Board::default();
    let mut row = thread("publisher", "running");
    row["pullRequests"] = json!([pr("failing")]);
    load(&mut board, vec![row.clone()]);
    key(&mut board, 2);
    assert!(board.smart.is_some());
    let mut merged = row.clone();
    merged["id"] = json!("owner");
    merged["pullRequests"][0]["url"] = json!("file:///unsafe");
    merged["pullRequests"][0]["snapshot"]["state"] = json!("merged");
    merged["pullRequests"][0]["snapshot"]["mergedAt"] = json!("2026-01-01T00:00:00Z");
    let now = timestamp(&json!("2026-01-01T01:00:00Z"));
    let data = snapshot(vec![merged, row]);
    board.update(Feed::parse(&data, "env", now), None);
    assert_eq!(board.rows.len(), 1);
    let item = &board.feed.entries[board.rows[0]];
    assert_eq!(item.detail, "Merged");
    assert!(!item.pr_attention());
    assert!(matches!(board.display(TARGET_DIAL), Some(LiveData::Card {name, sub, ..})
        if name == "0 open" && sub == "0 alerts · 1 merged"));
    assert!(matches!(key(&mut board, 5), Action::Open {link, ..} if link == "t3code://threads/env/owner"));
    assert_eq!(key(&mut board, 10), Action::Ignore);
    key(&mut board, 3);
    assert!(board.rows.is_empty());
    key(&mut board, 2);
    for time in [now - 3_600_001, now + 23 * 3_600_000] {
        board.update(Feed::parse(&data, "env", time), None);
        assert!(board.rows.is_empty());
    }
}

#[test]
fn only_new_watch_remarks_trigger_comment_attention() {
    let mut board = Board::default();
    let mut row = thread("publisher", "running");
    row["pullRequests"] = json!([pr("pending")]);
    row["pullRequests"][0]["watch"] = json!({
        "startedAt":"2026-01-01T00:00:00Z", "remarksThrough":"2026-01-01T01:00:00Z", "remarkIds":["one"]
    });
    load(&mut board, vec![row.clone()]);
    key(&mut board, 2);
    row["pullRequests"][0]["snapshot"]["updatedAt"] = json!("2026-01-02T00:00:00Z");
    row["pullRequests"][0]["watch"]["wakes"] = json!(2);
    load(&mut board, vec![row.clone()]);
    assert!(!board.feed.entries[board.rows[0]].pr_attention());
    assert!(board.smart.is_none());
    let prior = board.binding(5);
    row["pullRequests"][0]["watch"]["remarkIds"] = json!(["one", "two"]);
    load(&mut board, vec![row.clone()]);
    load(&mut board, vec![row.clone()]);
    assert_ne!(prior, board.binding(5));
    assert!(board.feed.entries[board.rows[0]].pr_attention());
    assert!(matches!(board.display(5), Some(LiveData::Tile {detail, ..}) if detail == "Comments"));
    let Action::Open { id, .. } = key(&mut board, 10) else { panic!() };
    board.acknowledge(&id, None);
    load(&mut board, vec![row.clone()]);
    assert!(!board.feed.entries[board.rows[0]].pr_attention());
    assert!(board.smart.is_none());
    row["pullRequests"][0]["watch"]["remarksThrough"] = json!("2026-01-02T00:00:00Z");
    row["pullRequests"][0]["watch"]["remarkIds"] = json!(["three"]);
    load(&mut board, vec![row]);
    assert!(board.feed.entries[board.rows[0]].pr_attention());
}

#[test]
fn pull_alerts_keep_independent_signals_and_sort_first() {
    let mut board = Board::default();
    let mut row = thread("publisher", "running");
    let mut failing = pr("failing");
    failing["number"] = json!(8);
    failing["snapshot"]["mergeability"] = json!("conflicting");
    failing["snapshot"]["reviewDecision"] = json!("changes-requested");
    failing["snapshot"]["isDraft"] = json!(true);
    row["pullRequests"] = json!([pr("passing"), failing]);
    load(&mut board, vec![row]);
    key(&mut board, 2);
    let alert = &board.feed.entries[board.rows[0]];
    assert!(alert.pr_attention());
    assert_eq!(alert.subtitle, "Fail / Edit / Conflict");
    assert!(!board.feed.entries[board.rows[1]].pr_attention());
    dial(&mut board, "cw");
    assert!(matches!(dial(&mut board, "down"), Action::Open {link, ..} if link.ends_with("/publisher")));
}

#[test]
fn radar_follows_work_and_restores_the_project_after_interruptions() {
    let mut b = Board::default();
    let coding = thread("contest", "running");
    let tests = thread("tests", "running");
    let mut review = thread("review", "running");
    review["title"] = json!("Review API");
    let mut decision = thread("approve", "running");
    decision["hasActionableProposedPlan"] = json!(true);
    let mut other = thread("other", "failed");
    other["projectId"] = json!("q");
    load(&mut b, vec![coding.clone(), tests.clone(), other.clone()]);
    b.project = Some("p".into());
    b.rebuild();
    assert_eq!(key(&mut b, 5), open("tests"));
    load(&mut b, vec![coding.clone(), tests.clone(), review.clone(), other.clone()]);
    assert_eq!(key(&mut b, 5), open("review"));
    load(&mut b, vec![coding.clone(), tests.clone(), decision, other.clone()]);
    assert_eq!(key(&mut b, 5), open("approve"));
    assert!(b.preview_deadline().is_none());
    load(&mut b, vec![coding.clone(), tests, other.clone()]);
    assert_eq!(key(&mut b, 5), open("tests"));
    load(&mut b, vec![coding, other]);
    assert_eq!(key(&mut b, 5), open("contest"));
    assert!(matches!(b.display(5), Some(LiveData::Tile { detail, .. }) if detail == "Coding"));
}

#[test]
fn pin_survives_other_views_and_pr_alerts_route_to_the_publisher() {
    let mut b = Board::default();
    let mut job = thread("build", "running");
    job["pullRequests"] = json!([pr("failing")]);
    load(&mut b, vec![job.clone()]);
    assert!(matches!(key(&mut b, 5), Action::Open { link, id }
        if link == "t3code://threads/env/build" && id.starts_with("pr/")));
    key(&mut b, 1);
    assert_eq!(key(&mut b, 5), open("build"));
    key(&mut b, 2);
    load(&mut b, vec![job.clone(), thread("urgent", "failed")]);
    assert_eq!(b.mode, Mode::Pulls);
    key(&mut b, 1);
    assert!(b.pinned);
    assert_eq!(b.rows.len(), 2);
    key(&mut b, 1);
    assert_eq!(b.rows.len(), 3);
    job["pullRequests"] = json!([pr("passing")]);
    load(&mut b, vec![job]);
    assert_eq!(b.rows.len(), 1);
    assert_eq!(key(&mut b, 5), open("build"));
}
