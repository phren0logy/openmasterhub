use super::Thread;
use super::inbox::Item;
use serde_json::{Value, json};
use std::io::Write;
use std::net::{SocketAddr, TcpStream};
use std::process::{Command, Stdio};
use std::time::{Duration, Instant};
use tungstenite::{Message, client::IntoClientRequest};

pub(super) fn userdata() -> Option<std::path::PathBuf> {
    let base = std::env::var_os("T3CODE_HOME")
        .map(std::path::PathBuf::from)
        .or_else(|| Some(std::path::PathBuf::from(std::env::var_os("HOME")?).join(".t3")))?;
    Some(base.join("userdata"))
}

pub(super) fn server() -> Option<SocketAddr> {
    let state: Value = serde_json::from_slice(&std::fs::read(userdata()?.join("server-runtime.json")).ok()?).ok()?;
    let addr: SocketAddr = state["origin"].as_str()?.strip_prefix("http://")?.parse().ok()?;
    addr.ip().is_loopback().then_some(addr)
}

pub(super) fn token(operate: bool) -> Option<String> {
    let mut command = Command::new("timeout");
    command.args([
        "-k",
        "1",
        "5",
        "t3",
        "auth",
        "session",
        "issue",
        "--ttl",
        "1m",
        "--label",
        "MasterHUB inbox",
        "--token-only",
        "--scope",
        "orchestration:read",
    ]);
    if operate {
        command.args(["--scope", "orchestration:operate"]);
    }
    let result = command.output().ok()?;
    let token = String::from_utf8(result.stdout).ok()?.trim().to_owned();
    (result.status.success() && !token.is_empty() && token.bytes().all(|byte| byte.is_ascii_graphic())).then_some(token)
}

fn snapshot(thread: &Thread, addr: SocketAddr, token: &str) -> Option<Value> {
    let id = thread.link.rsplit('/').next()?;
    fetch(addr, token, &format!("threads/{id}/bounded?deferWork=1&deferTurns=1&pruneOffWindowMessages=1"))
}

pub(super) fn fetch(addr: SocketAddr, token: &str, path: &str) -> Option<Value> {
    let url = format!("http://{addr}/api/orchestration/{path}");
    let mut child = Command::new("curl")
        .args([
            "-q",
            "--noproxy",
            "*",
            "--max-time",
            "4",
            "--max-filesize",
            "16777216",
            "-fs",
            "-H",
            "x-t3-orchestration-protocol: 2",
            "-H",
            "@-",
            &url,
        ])
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .spawn()
        .ok()?;
    let sent = writeln!(child.stdin.take()?, "Authorization: Bearer {token}");
    let result = child.wait_with_output().ok()?;
    sent.ok()?;
    result.status.success().then_some(())?;
    serde_json::from_slice(&result.stdout).ok()
}

fn question(thread: &Thread, snapshot: &Value, request: &str) -> Option<Item> {
    let projection = &snapshot["projection"];
    if projection["thread"]["id"] != thread.id {
        return None;
    }
    let pending = projection["runtimeRequests"].as_array()?.iter().find(|entry| entry["id"] == request)?;
    if pending["status"] != "pending" || pending["kind"] != "user_input" || pending["responseCapability"]["type"] != "live" {
        return None;
    }
    let prompt = projection["turnItems"]
        .as_array()?
        .iter()
        .find(|entry| entry["type"] == "user_input_request" && entry["requestId"] == request)?;
    let [single] = prompt["questions"].as_array()?.as_slice() else {
        return None;
    };
    if single["multiSelect"] == true || prompt["responseMode"] == "message" || single["id"].as_str()?.is_empty() {
        return None;
    }
    let options = single["options"]
        .as_array()?
        .iter()
        .map(|option| {
            let label = option["label"].as_str()?;
            let value = option.get("value").map_or(Some(label), Value::as_str)?;
            Some((label.to_owned(), value.to_owned()))
        })
        .collect::<Option<Vec<_>>>()?;
    Item::new(
        thread.link.clone(),
        single["question"].as_str()?,
        options,
        super::inbox::Target::Native(thread.id.clone(), request.to_owned(), thread.run.clone(), single.clone()),
    )
}

pub(super) fn read(thread: &Thread) -> Vec<Item> {
    if thread.requests.is_empty() {
        return vec![];
    }
    let Some(data) = server().and_then(|addr| snapshot(thread, addr, &token(false)?)) else {
        return vec![];
    };
    thread.requests.iter().filter_map(|id| question(thread, &data, id)).collect()
}

fn dispatch(addr: SocketAddr, token: &str, payload: Value) -> Option<()> {
    let timeout = Duration::from_secs(4);
    let stream = TcpStream::connect_timeout(&addr, timeout).ok()?;
    stream.set_read_timeout(Some(timeout)).ok()?;
    stream.set_write_timeout(Some(timeout)).ok()?;
    let mut request = format!("ws://{addr}/ws?orchestrationProtocol=2").into_client_request().ok()?;
    request.headers_mut().insert("Authorization", format!("Bearer {token}").parse().ok()?);
    let (mut socket, _) = tungstenite::client(request, stream).ok()?;
    let rpc = json!({"_tag":"Request","id":"1","tag":"orchestration.dispatchCommand","headers":[],"payload":payload});
    socket.send(Message::Text(rpc.to_string().into())).ok()?;
    let start = Instant::now();
    while start.elapsed() < timeout {
        if let Message::Text(text) = socket.read().ok()? {
            let result: Value = serde_json::from_str(&text).ok()?;
            if result["_tag"] == "Exit" && result["requestId"] == "1" {
                let _ = socket.close(None);
                return (result["exit"]["_tag"] == "Success" && result["exit"]["value"]["sequence"].is_u64()).then_some(());
            }
        }
    }
    None
}

pub(super) fn answer(item: &Item, value: &str, command_id: &str) -> Option<()> {
    let super::inbox::Target::Native(id, request, run, _) = &item.target else {
        return None;
    };
    let thread = super::lookup(id, 0)?;
    if &thread.run != run || !thread.requests.contains(request) || thread.link != item.link {
        return None;
    }
    let addr = server()?;
    let token = token(true)?;
    let data = snapshot(&thread, addr, &token)?;
    let payload = response(&thread, &data, item, value, command_id)?;
    dispatch(addr, &token, payload)
}

fn response(thread: &Thread, data: &Value, item: &Item, value: &str, command_id: &str) -> Option<Value> {
    let super::inbox::Target::Native(id, request, _, single) = &item.target else {
        return None;
    };
    if question(thread, data, request)? != *item || !item.options.iter().any(|(_, key)| key == value) {
        return None;
    }
    Some(json!({"type":"runtime-request.respond", "commandId":command_id, "threadId":id,
        "requestId":request, "answers":{(single["id"].as_str()?):value}}))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn fixture() -> (Thread, Value) {
        let thread = Thread {
            id: "a".into(),
            link: "t3code://threads/env/a".into(),
            title: "Example".into(),
            provider: "codex".into(),
            parent: 1,
            run: None,
            requests: vec!["pending".into()],
            status: masterhub_core::ipc::Status::Attention,
        };
        let data = json!({"projection":{
            "thread":{"id":"a"},
            "runtimeRequests":[{"id":"pending","kind":"user_input","status":"pending","responseCapability":{"type":"live"}}],
            "turnItems":[{"requestId":"pending","type":"user_input_request","questions":[{
                "id":"choice","question":"Choose a path","options":[
                    {"label":"Keep unchanged","value":"keep","description":"Leave as is"},
                    {"label":"Try another","description":"Change direction"}]
            }]}]
        }});
        (thread, data)
    }

    #[test]
    fn response_targets_live_request_and_exact_option_value() {
        let (thread, data) = fixture();
        let item = question(&thread, &data, "pending").unwrap();
        assert_eq!(item.options[1].1, "Try another");
        let answer = response(&thread, &data, &item, "keep", "command").unwrap();
        assert_eq!(
            answer,
            json!({"commandId":"command","threadId":"a","requestId":"pending",
            "type":"runtime-request.respond","answers":{"choice":"keep"}})
        );
        assert!(response(&thread, &data, &item, "Keep unchanged", "command").is_none());
    }

    #[test]
    fn reject_changed_and_non_selectable_requests() {
        let (thread, data) = fixture();
        let item = question(&thread, &data, "pending").unwrap();
        for (path, change) in [
            ("/thread/id", json!("other")),
            ("/runtimeRequests/0/status", json!("resolved")),
            ("/runtimeRequests/0/kind", json!("approval")),
            ("/runtimeRequests/0/responseCapability/type", json!("message")),
            ("/turnItems/0/requestId", json!("replacement")),
            ("/turnItems/0/questions/0/options/0/value", json!("other")),
            ("/turnItems/0/questions/0/options/0/description", json!("different")),
            ("/turnItems/0/questions/0/options", json!([])),
        ] {
            let mut changed = data.clone();
            *changed["projection"].pointer_mut(path).unwrap() = change;
            assert!(response(&thread, &changed, &item, "keep", "command").is_none(), "{path}");
        }
        let mut restarted = thread.clone();
        restarted.run = Some("different-run".into());
        assert!(response(&restarted, &data, &item, "keep", "command").is_none());
        let mut multi = data.clone();
        multi["projection"]["turnItems"][0]["questions"][0]["multiSelect"] = true.into();
        assert!(question(&thread, &multi, "pending").is_none());
        let mut bundled = data.clone();
        bundled["projection"]["turnItems"][0]["questions"].as_array_mut().unwrap().push(json!({}));
        assert!(question(&thread, &bundled, "pending").is_none());
    }

    #[test]
    fn loopback_rpc_requires_matching_success() {
        use std::net::TcpListener;
        for success in [false, true] {
            let listener = TcpListener::bind("127.0.0.1:0").unwrap();
            let addr = listener.local_addr().unwrap();
            let server = std::thread::spawn(move || {
                let mut socket = tungstenite::accept(listener.accept().unwrap().0).unwrap();
                let request: Value = serde_json::from_str(socket.read().unwrap().to_text().unwrap()).unwrap();
                assert_eq!(request["tag"], "orchestration.dispatchCommand");
                assert_eq!(request["payload"]["requestId"], "pending");
                for id in ["2", "1"] {
                    let exit = if id == "2" || success {
                        json!({"_tag":"Success","value":{"sequence":42}})
                    } else {
                        json!({"_tag":"Failure"})
                    };
                    socket.send(Message::Text(json!({"_tag":"Exit","requestId":id,"exit":exit}).to_string().into())).unwrap();
                }
            });
            assert_eq!(dispatch(addr, "test", json!({"requestId":"pending"})).is_some(), success);
            server.join().unwrap();
        }
    }
}
