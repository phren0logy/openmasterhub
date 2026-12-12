use masterhub_core::ipc::Status;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Thread {
    pub id: String,
    pub title: String,
    pub link: String,
    pub status: Status,
    pub parent: u32,
    pub provider: String,
    pub requests: Vec<String>,
    pub run: Option<String>,
}

#[cfg(target_os = "linux")]
mod inbox;
#[cfg(target_os = "linux")]
mod native;
#[cfg(target_os = "linux")]
pub(crate) mod board;

#[cfg(target_os = "linux")]
mod linux {
    use super::*;
    use crate::controller::Msg;
    use serde::Deserialize;
    use std::collections::BTreeMap;
    use std::fs;
    use std::os::unix::fs::MetadataExt;
    use std::process::Command;
    use std::sync::mpsc::Sender;
    use std::time::{Duration, Instant};

    #[derive(Deserialize)]
    struct Response {
        thread: Metadata,
    }

    #[derive(Deserialize)]
    #[serde(rename_all = "camelCase")]
    struct Metadata {
        thread_id: String,
        title: String,
        link: String,
        status: String,
        provider_instance_id: String,
        pending_request_count: usize,
        #[serde(default)]
        pending_question_request_ids: Vec<String>,
        latest_run_id: Option<String>,
        archived: bool,
    }

    pub(super) fn valid_id(id: &str) -> bool {
        !id.is_empty()
            && id.len() <= 1024
            && id.as_bytes()[0].is_ascii_alphanumeric()
            && id.bytes().all(|byte| byte.is_ascii_alphanumeric() || b"-_:%.".contains(&byte))
    }

    fn parse(bytes: &[u8], id: &str, parent: u32) -> Option<Thread> {
        let Response { thread } = serde_json::from_slice(bytes).ok()?;
        if thread.archived || thread.thread_id != id || !valid_id(id) {
            return None;
        }
        let path = thread.link.strip_prefix("https://app.t3.codes/threads/")?;
        let (environment, segment) = path.split_once('/')?;
        if !valid_id(environment) || segment != id.replace('%', "%25").replace(':', "%3A") {
            return None;
        }
        let status = match thread.status.as_str() {
            _ if thread.pending_request_count > 0 => Status::Attention,
            "running" | "waiting" | "pending" => Status::Working,
            "completed" | "idle" | "cancelled" | "failed" => Status::Ready,
            _ => return None,
        };
        let title = thread.title.split_whitespace().collect::<Vec<_>>().join(" ");
        Some(Thread {
            id: id.to_owned(),
            title: if title.is_empty() { "T3 Code".into() } else { title.chars().take(120).collect() },
            link: format!("t3code://threads/{path}"),
            status,
            parent,
            provider: thread.provider_instance_id,
            requests: thread.pending_question_request_ids,
            run: thread.latest_run_id,
        })
    }

    fn connections() -> std::io::Result<BTreeMap<String, u32>> {
        let uid = fs::metadata("/proc/self")?.uid();
        let mut ids = BTreeMap::new();
        for entry in fs::read_dir("/proc")?.flatten() {
            let path = entry.path();
            if entry.file_name().to_string_lossy().parse::<u32>().is_err()
                || !entry.metadata().is_ok_and(|metadata| metadata.uid() == uid)
                || fs::read_to_string(path.join("comm")).as_deref().ok() != Some("masterhubd\n")
            {
                continue;
            }
            let Ok(command) = fs::read(path.join("cmdline")) else { continue };
            if command.split(|byte| *byte == 0).nth(1) != Some(b"mcp") {
                continue;
            }
            let Ok(env) = fs::read(path.join("environ")) else { continue };
            let Some(value) = env.split(|byte| *byte == 0).find_map(|pair| pair.strip_prefix(b"T3CODE_THREAD_ID=")) else {
                continue;
            };
            let Ok(id) = std::str::from_utf8(value) else { continue };
            let Ok(stat) = fs::read_to_string(path.join("stat")) else { continue };
            if valid_id(id)
                && let Some(parent) = stat.rsplit_once(')').and_then(|(_, tail)| tail.split_whitespace().nth(1)?.parse().ok())
            {
                ids.insert(id.to_owned(), parent);
            }
        }
        Ok(ids)
    }

    pub(crate) fn lookup(id: &str, parent: u32) -> Option<Thread> {
        if !valid_id(id) {
            return None;
        }
        let output = Command::new("timeout")
            .args(["-k", "1", "5", "t3", "thread", "show", id, "--messages", "0", "--json"])
            .output()
            .ok()?;
        if !output.status.success() {
            return None;
        }
        parse(&output.stdout, id, parent)
    }

    pub fn spawn(sender: Sender<Msg>, config: &masterhub_core::config::Config) -> std::io::Result<()> {
        if config.profiles.iter().any(|profile| profile.pages.iter().any(|page| page.name == super::board::PAGE)) {
            super::board::spawn(sender.clone())?;
        }
        let inbox = super::inbox::spawn(config)?;
        std::thread::Builder::new().name("t3".into()).spawn(move || {
            let mut cache = BTreeMap::<String, (Instant, Thread)>::new();
            let mut previous = Vec::new();
            loop {
                let Ok(ids) = connections() else { return };
                cache.retain(|id, (_, thread)| ids.get(id) == Some(&thread.parent));
                for (id, parent) in ids {
                    if let Some((updated, thread)) = cache.get(&id) {
                        let interval = if thread.status == Status::Attention { 4 } else { 10 };
                        if updated.elapsed() < Duration::from_secs(interval) {
                            continue;
                        }
                    }
                    if let Some(thread) = lookup(&id, parent) {
                        cache.insert(id, (Instant::now(), thread));
                    } else if cache.get(&id).is_some_and(|(updated, _)| updated.elapsed() > Duration::from_secs(90)) {
                        cache.remove(&id);
                    }
                }
                let current: Vec<_> = cache.values().map(|(_, thread)| thread.clone()).collect();
                if current != previous {
                    let _ = inbox.send(current.clone());
                    if sender.send(Msg::T3Threads(current.clone())).is_err() {
                        return;
                    }
                    previous = current;
                }
                std::thread::sleep(Duration::from_secs(3));
            }
        })?;
        Ok(())
    }

    #[cfg(test)]
    mod tests {
        use super::*;

        #[test]
        fn links_require_an_exact_thread_and_environment() {
            let mut meta = serde_json::json!({
                "thread": {
                    "threadId": "thread:task%3A1", "title": "Build\n  project", "status": "waiting",
                    "link": "https://app.t3.codes/threads/env/thread%3Atask%253A1",
                    "pendingRequestCount": 0, "archived": false, "providerInstanceId": "codex"
                }
            });
            let read = |value: &serde_json::Value| parse(&serde_json::to_vec(value).unwrap(), "thread:task%3A1", 123);
            let thread = read(&meta).unwrap();
            assert_eq!(thread.link, "t3code://threads/env/thread%3Atask%253A1");
            assert_eq!(thread.title, "Build project");
            assert_eq!(thread.status, Status::Working);
            meta["thread"]["pendingRequestCount"] = 1.into();
            assert_eq!(read(&meta).unwrap().status, Status::Attention);
            meta["thread"]["archived"] = true.into();
            assert!(read(&meta).is_none());
            meta["thread"]["archived"] = false.into();
            for link in [
                "https://app.t3.codes/threads/env/other",
                "https://app.t3.codes/threads/env/thread%3Atask%253A1?prompt=unexpected",
                "https://app.t3.codes/threads/env/extra/thread%3Atask%253A1",
                "file:///tmp/other",
            ] {
                meta["thread"]["link"] = link.into();
                assert!(read(&meta).is_none());
            }
            assert!(!valid_id("--help"));
        }
    }
}

#[cfg(target_os = "linux")]
pub(crate) use linux::lookup;
#[cfg(target_os = "linux")]
pub use linux::spawn;
