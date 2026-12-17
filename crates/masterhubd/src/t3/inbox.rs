use super::{Thread, linux::valid_id, native};
use crate::mcp::ask::{self, Answer, Ask};
use masterhub_core::ipc::Status;
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use std::process::Command;
use std::sync::mpsc::{self, Sender};
use std::time::{Duration, Instant};

#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) enum Target {
    Native(String, String, Value),
    Workflow(Value),
    Open(String, Option<String>, Vec<String>),
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) struct Item {
    pub link: String,
    title: String,
    pub(super) options: Vec<(String, String)>,
    pub target: Target,
}

impl Item {
    pub fn new(link: String, title: &str, options: Vec<(String, String)>, target: Target) -> Option<Self> {
        if title.trim().is_empty() || !(1..=ask::MAX_CHOICES).contains(&options.len()) {
            return None;
        }
        for (index, (label, value)) in options.iter().enumerate() {
            if label.trim().is_empty()
                || value.trim().is_empty()
                || options[..index].iter().any(|(prior, key)| prior == label || key == value)
            {
                return None;
            }
        }
        Some(Self { link, title: title.to_owned(), options, target })
    }

    fn card(&self, count: usize) -> Ask {
        let choices = self
            .options
            .iter()
            .enumerate()
            .map(|(index, (label, _))| {
                let short = label.split_whitespace().collect::<Vec<_>>().join(" ");
                let text = if short.chars().count() > 9 {
                    format!("{} {}…", index + 1, short.chars().take(6).collect::<String>())
                } else {
                    format!("{} {short}", index + 1)
                };
                (text, None)
            })
            .collect();
        let mut card =
            Ask::new(self.title.trim().chars().take(ask::MAX_QUESTION).collect(), choices, None).expect("validated question");
        card.inbox = true;
        card.from = Some(format!("T3 · {count}"));
        if !matches!(&self.target, Target::Open(_, _, requests) if requests.is_empty()) {
            card.link = Some(self.link.clone());
        }
        card
    }

    fn respond(&self, card: &Ask, label: &str) -> Option<()> {
        let index = card.choices.iter().position(|(text, _)| text == label)?;
        let value = &self.options.get(index)?.1;
        let key = format!("hub-{:x}", Sha256::digest(format!("{:?}", self.target)));
        match &self.target {
            Target::Open(..) => crate::claude::open_link(&self.link).ok(),
            Target::Native(..) => native::answer(self, value, &key),
            Target::Workflow(raw) => {
                if !workflows()?.contains(self) {
                    return None;
                }
                let result = Command::new("timeout")
                    .args([
                        "-k",
                        "1",
                        "5",
                        "t3",
                        "workflow",
                        "signal",
                        "--run",
                        raw["runId"].as_str()?,
                        "--wait",
                        raw["name"].as_str()?,
                        "--id",
                        &key,
                        &json!({"choice":value}).to_string(),
                    ])
                    .output()
                    .ok()?;
                result.status.success().then_some(())
            }
        }
    }
}

fn workflow_link(raw: &Value) -> Option<String> {
    let environment = raw["thread"]["environmentId"].as_str()?;
    let id = raw["thread"]["threadId"].as_str()?;
    if !valid_id(environment)
        || !valid_id(id)
        || !valid_id(raw["runId"].as_str()?)
        || !valid_id(raw["name"].as_str()?)
        || raw["askedAt"].as_str()?.is_empty()
    {
        return None;
    }
    Some(format!("t3code://threads/{environment}/{}", id.replace('%', "%25").replace(':', "%3A")))
}

fn workflow(raw: &Value) -> Option<Item> {
    let link = workflow_link(raw)?;
    let request = &raw["request"];
    let title = request["title"].as_str()?;
    let options = request["choices"]
        .as_array()?
        .iter()
        .map(|choice| {
            let value = choice.as_str()?.to_owned();
            Some((value.clone(), value))
        })
        .collect::<Option<Vec<_>>>()?;
    if request.get("choiceDetails").is_some_and(|details| {
        details
            .as_array()
            .is_none_or(|entries| entries.iter().any(|entry| entry.get("requireReason").is_some_and(|flag| flag != false)))
    }) {
        return None;
    }
    Item::new(link, title, options, Target::Workflow(raw.clone()))
}

fn workflow_card(raw: &Value) -> Option<Item> {
    if let Some(item) = workflow(raw) {
        return Some(item);
    }
    let link = workflow_link(raw)?;
    let title = raw["request"]["title"].as_str().filter(|text| !text.trim().is_empty()).unwrap_or("Open workflow in T3");
    Some(Item {
        link,
        title: title.to_owned(),
        options: vec![("Open T3".into(), String::new())],
        target: Target::Open(
            raw["runId"].as_str()?.into(),
            Some(raw["name"].as_str()?.into()),
            vec![raw["askedAt"].as_str()?.into()],
        ),
    })
}

fn workflows() -> Option<Vec<Item>> {
    let result = Command::new("timeout").args(["-k", "1", "5", "t3", "workflow", "questions", "--json"]).output().ok()?;
    if !result.status.success() {
        return None;
    }
    let rows: Vec<Value> = serde_json::from_slice(&result.stdout).ok()?;
    Some(rows.iter().filter_map(workflow_card).collect())
}

fn collect(threads: &[Thread]) -> Vec<Item> {
    let mut items = Vec::new();
    for thread in threads {
        let questions = native::read(thread);
        if questions.is_empty() {
            items.push(Item {
                link: thread.link.clone(),
                title: thread.title.clone(),
                options: vec![("Open T3".into(), String::new())],
                target: Target::Open(thread.id.clone(), thread.run.clone(), thread.requests.clone()),
            });
        } else {
            items.extend(questions);
        }
    }
    items
}

pub(super) fn spawn(config: &masterhub_core::config::Config) -> std::io::Result<Sender<Vec<Thread>>> {
    let font = config.font.clone();
    let ring = config.status.attention;
    let (sender, threads) = mpsc::channel::<Vec<Thread>>();
    let (updates, receiver) = mpsc::channel::<Vec<Item>>();
    std::thread::Builder::new().name("t3-questions".into()).spawn(move || {
        let mut active = vec![];
        let mut native = vec![];
        let mut workflow = vec![];
        let mut next = Instant::now();
        loop {
            match threads.recv_timeout(next.saturating_duration_since(Instant::now())) {
                Ok(current) => {
                    let incoming: Vec<_> = current.into_iter().filter(|thread| thread.status == Status::Attention).collect();
                    if incoming != active {
                        native = collect(&incoming);
                        active = incoming;
                    }
                }
                Err(mpsc::RecvTimeoutError::Disconnected) => return,
                Err(mpsc::RecvTimeoutError::Timeout) => {}
            }
            if Instant::now() >= next {
                next = Instant::now() + Duration::from_secs(15);
                workflow = workflows().unwrap_or_default();
            }
            let mut items: Vec<_> = native.iter().chain(&workflow).cloned().collect();
            items.sort_by_key(|item| matches!(item.target, Target::Open(..)));
            if updates.send(items).is_err() {
                return;
            }
        }
    })?;
    std::thread::Builder::new().name("t3-inbox".into()).spawn(move || {
        let mut handled = Vec::new();
        while let Ok(mut items) = receiver.recv() {
            loop {
                handled.retain(|item| items.contains(item));
                let mut pending = items.iter().filter(|item| !handled.contains(item));
                let Some(item) = pending.next().cloned() else { break };
                let mut card = item.card(1 + pending.count());
                card.font = font.clone();
                card.ring = ring;
                let updates_pending = std::cell::RefCell::new(None);
                let poll = || match receiver.try_recv() {
                    Ok(new) => {
                        let cancelled = !new.contains(&item)
                            || (matches!(item.target, Target::Open(..))
                                && new.iter().any(|candidate| {
                                    !matches!(candidate.target, Target::Open(..)) && !handled.contains(candidate)
                                }));
                        updates_pending.replace(Some(new));
                        cancelled.then_some(Answer::Cancelled)
                    }
                    Err(mpsc::TryRecvError::Disconnected) => Some(Answer::Cancelled),
                    _ => None,
                };
                let answer = ask::run(&card, &poll, &|| {});
                if let Some(new) = updates_pending.take() {
                    items = new;
                    if !items.contains(&item) || matches!(answer, Ok(Answer::Cancelled)) {
                        continue;
                    }
                }
                // Retry on the next feed update if the hub was unplugged.
                if answer.is_err() { break; }
                if let Ok(Answer::Chose(label)) = answer
                    && item.respond(&card, &label).is_none()
                {
                    log::warn!("T3 question changed or answer was not confirmed; check T3");
                    let _ = crate::claude::open_link(&item.link);
                }
                handled.push(item);
            }
        }
    })?;
    Ok(sender)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sample() -> Value {
        json!({"runId":"job:1","name":"pick","askedAt":"today",
            "thread":{"threadId":"thread:1","environmentId":"env"},
            "request":{"title":"Which approach?","choices":["Similar long name A","Similar long name B"]}})
    }

    #[test]
    fn numbered_keys_keep_full_values_and_order() {
        let item = workflow(&sample()).unwrap();
        let card = item.card(2);
        assert_eq!(card.link.as_deref(), Some("t3code://threads/env/thread%3A1"));
        assert!(card.choices[0].0.starts_with("1 "));
        assert!(card.choices[1].0.starts_with("2 "));
        assert_eq!(item.options[1].1, "Similar long name B");
        let mut next = sample();
        next["askedAt"] = "tomorrow".into();
        assert_ne!(workflow(&next).unwrap(), item);
    }

    #[test]
    fn workflows_require_an_unambiguous_selection() {
        let mut raw = sample();
        raw["request"]["choiceDetails"] = json!([{"value":"Similar long name A","requireReason":true}]);
        assert!(workflow(&raw).is_none());
        assert!(matches!(workflow_card(&raw).unwrap().target, Target::Open(..)));
        for invalid in [json!([]), json!(["A", "A"]), json!(["A", "B", "C", "D", "E", "F"]), json!([null])] {
            let mut raw = sample();
            raw["request"]["choices"] = invalid;
            assert!(workflow(&raw).is_none());
        }
        for invalid in [json!(null), json!({"environmentId":"env","threadId":"a/b"})] {
            let mut raw = sample();
            raw["thread"] = invalid;
            assert!(workflow(&raw).is_none());
        }
    }
}
