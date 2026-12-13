//! One supervised, read-only discovery process. Its only transport is a private
//! stdout pipe. No registration, activation or write credentials on this path.
use super::{Thread, board::Feed, inbox, linux, native};
use crate::controller::Msg;
use anyhow::{Result, ensure};
use masterhub_core::{config::Config, ipc::Status};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::collections::BTreeMap;
use std::io::{BufRead, BufReader, Read, Write};
use std::os::fd::OwnedFd;
use std::os::unix::{net::UnixStream, process::CommandExt};
use std::process::{Command, Stdio};
use std::sync::mpsc::Sender;
use std::time::{Duration, Instant};

#[derive(Serialize, Deserialize, PartialEq, Eq, Default, Clone)]
struct Snapshot {
    board: Feed,
    threads: Vec<Thread>,
}

#[derive(Serialize, Deserialize)]
struct Frame {
    version: u8,
    snapshot: Option<Snapshot>,
}

fn project(data: &Value, env: &str, ids: &BTreeMap<String, u32>, now: i64) -> Option<Snapshot> {
    let board = Feed::parse(data, env, now)?;
    let mut threads = Vec::new();
    for row in data["threads"].as_array()? {
        let Some(id) = row["id"].as_str() else { continue };
        let Some(&parent) = ids.get(id) else { continue };
        if !linux::valid_id(id) || !row["archivedAt"].is_null() || !row["deletedAt"].is_null() {
            continue;
        }
        let status = match row["status"].as_str() {
            _ if !row["pendingRuntimeRequest"].is_null() => Status::Attention,
            Some("running" | "waiting" | "pending") => Status::Working,
            Some("completed" | "idle" | "cancelled" | "failed" | "interrupted") => Status::Ready,
            _ => continue,
        };
        let title = row["title"].as_str().unwrap_or("").split_whitespace().collect::<Vec<_>>().join(" ");
        threads.push(Thread {
            id: id.to_owned(),
            parent,
            status,
            title: if title.is_empty() { "T3 Code".into() } else { title.chars().take(120).collect() },
            link: format!("t3code://threads/{env}/{}", id.replace('%', "%25").replace(':', "%3A")),
            provider: row["providerInstanceId"].as_str().unwrap_or_default().into(),
            requests: vec![],
            run: row["latestRunId"].as_str().map(str::to_owned),
        });
    }
    threads.sort_by(|a, b| a.id.cmp(&b.id));
    Some(Snapshot { board, threads })
}

#[derive(Default)]
struct Source {
    auth: Option<(Instant, String)>,
    pending: BTreeMap<String, (Value, Thread)>,
}

impl Source {
    fn poll(&mut self) -> Option<Snapshot> {
        let env = std::fs::read_to_string(native::userdata()?.join("environment-id")).ok()?;
        let addr = native::server()?;
        if self.auth.as_ref().is_none_or(|(start, _)| start.elapsed() >= Duration::from_secs(45)) {
            self.auth = Some((Instant::now(), native::token(false)?));
        }
        let data = native::fetch(addr, &self.auth.as_ref()?.1, "shell")?;
        let mut current = project(&data, env.trim(), &linux::connections().ok()?, jiff::Timestamp::now().as_millisecond())?;
        // Only the CLI identifies which pending requests are selectable questions.
        // Cache for the lifetime of that exact pending request and run.
        let mut previous = std::mem::take(&mut self.pending);
        // Bound latency even if the CLI hangs on a large queue. Unresolved
        // entries remain navigation-only until their detail is available.
        let mut budget = 2;
        for thread in current.threads.iter_mut().filter(|t| t.status == Status::Attention) {
            let request = &data["threads"].as_array()?.iter().find(|r| r["id"] == thread.id)?["pendingRuntimeRequest"];
            let cached = previous
                .remove(&thread.id)
                .filter(|(key, t)| key == request && t.run == thread.run && t.parent == thread.parent && t.link == thread.link);
            let detail = cached.map(|(_, t)| t).or_else(|| {
                if budget == 0 {
                    return None;
                }
                budget -= 1;
                linux::lookup(&thread.id, thread.parent)
            });
            if let Some(t) = detail.filter(|t| t.link == thread.link && t.run == thread.run && t.status == Status::Attention) {
                thread.requests = t.requests;
                self.pending.insert(thread.id.clone(), (request.clone(), thread.clone()));
            }
        }
        Some(current)
    }
}

pub(crate) fn run() -> Result<()> {
    let mut source = Source::default();
    let mut delay = 1;
    let mut history = super::board::Activity::load();
    loop {
        let snapshot = source.poll();
        if let Some(current) = &snapshot {
            history.record(&current.board);
            delay = 4;
        } else {
            source = Source::default();
            delay = (delay * 2).min(24);
        }
        let mut out = std::io::stdout().lock();
        serde_json::to_writer(&mut out, &Frame { version: 1, snapshot })?;
        writeln!(out)?;
        out.flush()?;
        drop(out);
        std::thread::sleep(Duration::from_secs(delay));
    }
}

pub(super) fn valid_link(link: &str, id: Option<&str>) -> bool {
    let Some((env, segment)) = link.strip_prefix("t3code://threads/").and_then(|path| path.split_once('/')) else { return false };
    let decoded = segment.replace("%3A", ":").replace("%25", "%");
    linux::valid_id(env)
        && linux::valid_id(&decoded)
        && id.is_none_or(|id| decoded == id)
        && decoded.replace('%', "%25").replace(':', "%3A") == segment
}

fn receive(input: impl Read, mut publish: impl FnMut(Option<Snapshot>) -> Result<()>) -> Result<()> {
    let mut reader = BufReader::new(input);
    let mut line = Vec::new();
    loop {
        line.clear();
        reader.by_ref().take(16 * 1024 * 1024).read_until(b'\n', &mut line)?;
        ensure!(line.last() == Some(&b'\n'), "missing or oversized companion frame");
        let frame: Frame = serde_json::from_slice(&line)?;
        ensure!(frame.version == 1, "unsupported T3 feed");
        if let Some(snapshot) = &frame.snapshot {
            ensure!(
                snapshot.board.valid_links()
                    && snapshot.threads.iter().all(|thread| { valid_link(&thread.link, Some(&thread.id)) }),
                "invalid companion link"
            );
        }
        publish(frame.snapshot)?;
    }
}

fn supervise(publish: impl FnMut(Option<Snapshot>) -> Result<()>) -> Result<()> {
    let (read, write) = UnixStream::pair()?;
    read.set_read_timeout(Some(Duration::from_secs(38)))?;
    let mut cmd = if let Some(path) = std::env::var_os("MASTERHUB_T3_SOURCE") {
        Command::new(path)
    } else {
        let mut cmd = Command::new(std::env::current_exe()?);
        cmd.arg0("masterhub-t3").arg("t3-companion");
        cmd
    };
    let mut child = cmd.stdin(Stdio::null()).stdout(OwnedFd::from(write)).spawn()?;
    drop(cmd);
    let result = receive(read, publish);
    let _ = child.kill();
    let _ = child.wait();
    result
}

pub fn spawn(sender: Sender<Msg>, config: &Config) -> std::io::Result<()> {
    let inbox = inbox::spawn(config)?;
    std::thread::Builder::new().name("t3".into()).spawn(move || {
        let mut previous = None;
        let mut publish = |snapshot: Option<Snapshot>| -> Result<()> {
            if previous.as_ref() == Some(&snapshot) {
                return Ok(());
            }
            let threads = snapshot.as_ref().map(|s| s.threads.clone()).unwrap_or_default();
            if previous.as_ref().and_then(Option::as_ref).map(|s: &Snapshot| &s.threads) != Some(&threads) {
                inbox.send(threads.clone())?;
                sender.send(Msg::T3Threads(threads))?;
            }
            sender.send(Msg::T3Board(snapshot.as_ref().map(|s| s.board.clone())))?;
            previous = Some(snapshot);
            Ok(())
        };
        if publish(None).is_err() {
            return;
        }
        loop {
            if let Err(e) = supervise(&mut publish) {
                log::warn!("T3 companion stopped: {e}");
            }
            if publish(None).is_err() {
                return;
            }
            std::thread::sleep(Duration::from_secs(3));
        }
    })?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn projection_joins_only_connected_threads_and_drops_message_content() {
        let data = json!({"schemaVersion":2,"projects":[],"threads":[
            {"id":"a:b","projectId":"p","title":"A","providerInstanceId":"codex","status":"running","latestVisibleMessage":"private"},
            {"id":"idle","projectId":"p","title":"B","status":"idle"},
            {"id":"gone","projectId":"p","title":"C","archivedAt":"now","status":"running"},
            {"id":"question","projectId":"p","title":"D","status":"running","pendingRuntimeRequest":{"id":"1","text":"private"}}
        ]});
        let ids = BTreeMap::from([("a:b".into(), 7), ("gone".into(), 8), ("question".into(), 9)]);
        let s = project(&data, "env", &ids, 0).unwrap();
        assert_eq!(s.threads.len(), 2);
        assert_eq!(s.threads[0].status, Status::Working);
        assert_eq!(s.threads[0].parent, 7);
        assert_eq!(s.threads[1].status, Status::Attention);
        let frame = serde_json::to_string(&Frame { version: 1, snapshot: Some(s) }).unwrap();
        assert!(!frame.contains("private"));
        let mut states = vec![];
        let bytes = format!("{frame}\n{{\"version\":1,\"snapshot\":null}}\n{frame}\n");
        assert!(
            receive(bytes.as_bytes(), |v| {
                states.push(v.is_some());
                Ok(())
            })
            .is_err()
        );
        assert_eq!(states, [true, false, true]);
        for malformed in [frame.replace("t3code://", "file://"), frame.replace("\"version\":1", "\"version\":2"), "{".into()] {
            assert!(receive(format!("{malformed}\n").as_bytes(), |_| panic!("invalid frame reached controller")).is_err());
        }
        assert!(!valid_link("t3code://threads/env/wrong", Some("a:b")));
        assert!(valid_link("t3code://threads/env/a%3Ab%253A", Some("a:b%3A")));
    }
}
