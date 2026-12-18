#![cfg(target_os = "linux")]
use serde_json::{Value, json};
use std::io::Write;
use std::process::{Command, Stdio};

fn replay(events: Vec<Value>) -> Vec<Value> {
    let mut child = Command::new(env!("CARGO_BIN_EXE_masterhubd"))
        .arg("t3-sim")
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .spawn()
        .unwrap();
    let mut input = child.stdin.take().unwrap();
    let writer = std::thread::spawn(move || {
        for event in events {
            writeln!(input, "{event}").unwrap();
        }
    });
    let result = child.wait_with_output().unwrap();
    writer.join().unwrap();
    assert!(result.status.success());
    String::from_utf8(result.stdout).unwrap().lines().map(|line| serde_json::from_str(line).unwrap()).collect()
}

#[test]
fn simultaneous_questions_take_only_their_own_controls_and_restore_the_board() {
    let dir = std::env::temp_dir().join(format!("omh-sim-{}", std::process::id()));
    std::fs::create_dir(&dir).unwrap();
    let draw = |name: &str| json!({"render":dir.join(name)});
    let results = replay(vec![
        json!({"demo":500}),
        draw("before.png"),
        json!({"question":{"text":"Choose first","choices":["A","B"]}}),
        json!({"question":{"text":"Choose second","choices":["C"]}}),
        draw("first.png"),
        json!({"input":["key",4,"down"]}),
        json!({"input":["key",1,"down"]}),
        json!({"input":["key",1,"up"]}),
        draw("second.png"),
        json!({"input":["dial",0,"down"]}),
        draw("after.png"),
        json!({"input":["roller",0,"away"]}),
        json!({"input":["roller",1,"away"]}),
        json!({"input":["dial",0,"down"]}),
        json!("offline"),
        json!({"input":["key",5,"down"]}),
        json!({"demo":500}),
        json!({"input":["key",5,"down"]}),
    ]);
    assert_eq!(results[5]["pending"], 2);
    assert_eq!(results[6]["choice"], "B");
    assert_eq!(results[7]["pending"], 1);
    assert_eq!(results[9]["pending"], 0);
    assert_ne!(results[11]["rows"], results[0]["rows"]);
    assert!(results[13]["action"].as_str().unwrap().starts_with("Open"));
    assert_eq!(results[15]["action"], "Ignore");
    assert!(results[17]["action"].as_str().unwrap().starts_with("Open"));
    let read = |name: &str| image::open(dir.join(name)).unwrap().to_rgb8();
    let before = read("before.png");
    assert_eq!(before.dimensions(), (652, 278));
    assert_eq!(before, read("after.png"));
    let first = read("first.png");
    let second = read("second.png");
    assert!(first != second && first != before);
    for y in 92..240 {
        for x in 8..384 {
            assert_eq!(first.get_pixel(x, y), before.get_pixel(x, y));
        }
    }
    std::fs::remove_dir_all(dir).unwrap();
}

#[test]
fn rapid_attention_churn_never_activates_another_row() {
    let mut events = vec![];
    for n in 0..50 {
        let threads: Vec<_> = (0..500)
            .map(|i| {
                let mut row = json!({"id":format!("job-{i}"),"title":"Identical","projectId":"p","status":"running"});
                if i == n {
                    row["pendingRuntimeRequest"] = json!({"id":n});
                }
                row
            })
            .collect();
        events.push(json!({"snapshot":{"schemaVersion":2,"projects":[],"threads":threads}}));
        events.push(json!({"input":["key",5,"down"]}));
    }
    let result = replay(events);
    assert_eq!(result.len(), 100);
    for (n, pair) in result.as_chunks::<2>().0.iter().enumerate() {
        assert_eq!(pair[0]["rows"][0], format!("job-{n} t3code://threads/sim/job-{n}"));
        assert!(pair[1]["action"].as_str().unwrap().contains(&format!("id: \"job-{n}\"")));
    }
}

#[test]
fn activation_survives_a_minimal_feed_but_tree_and_pr_views_need_more() {
    // Model what an adapter could retain from session identity, project and status alone.
    // This exercises our board, not a proposed upstream wire format.
    let parent = json!({"id":"root","projectId":"p","title":"Parent","status":"running"});
    let child = json!({"id":"child","projectId":"p","title":"Child","status":"completed"});
    let run = |mut parent: Value, mut child: Value, rich: bool| {
        if rich {
            parent["pullRequests"] = json!([{"repository":"example/hub","number":42,
                "snapshot":{"state":"open","checksState":"passing"}}]);
            child["lineage"] = json!({"parentThreadId":"root","relationshipToParent":"subagent"});
        }
        replay(vec![
            json!({"snapshot":{"schemaVersion":2,"projects":[{"id":"p","title":"Project"}],
                "threads":[parent,child]}}),
            json!({"input":["key",5,"down"]}),
            json!({"input":["key",2,"down"]}),
            json!({"input":["key",4,"down"]}),
            json!("offline"),
            json!({"input":["key",5,"down"]}),
        ])
    };
    let full = run(parent.clone(), child.clone(), true);
    let minimal = run(parent, child, false);
    assert_eq!(minimal[1]["action"], full[1]["action"]);
    assert!(minimal[1]["action"].as_str().unwrap().starts_with("Open"));
    for view in [2, 3] {
        assert!(full[view]["rows"][0].is_string());
        assert!(minimal[view]["rows"].as_array().unwrap().iter().all(Value::is_null));
    }
    assert_eq!(minimal[5]["action"], "Ignore");
}

#[test]
fn simulated_source_retires_offline_and_replaces_on_reconnect() {
    let results = replay(vec![
        json!({"demo": 20}), json!("sessions"),
        json!("offline"), json!("sessions"),
        json!({"demo": 1}), json!("sessions"),
    ]);
    assert_eq!(results[1]["source"]["sessions"].as_array().unwrap().len(), 20);
    assert_eq!(results[3], json!({"source": null}));
    let source = &results[5]["source"];
    assert_eq!(source["instance"], "sim");
    assert_eq!(source["sessions"].as_array().unwrap().len(), 1);
    assert_eq!(source["sessions"][0]["id"], "task-0");
    assert_eq!(source["sessions"][0]["state"], "waiting");
}
