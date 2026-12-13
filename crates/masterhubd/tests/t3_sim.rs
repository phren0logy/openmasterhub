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
