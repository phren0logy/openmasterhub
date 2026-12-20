use super::{Thread, linux::valid_id, native};
use crate::mcp::ask::{self, Answer, Ask};
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use std::collections::BTreeMap;
use std::process::Command;
use std::sync::mpsc::{self, Sender};
use std::time::{Duration, Instant};

#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) enum Target {
    Native(String, String, Option<String>, Value),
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
            // Four lines on the dial. Keep verbose choices on the desktop.
            if label.trim().is_empty()
                || label.chars().count() > 36
                || label.chars().any(char::is_control)
                || value.trim().is_empty()
                || options[..index].iter().any(|(prior, key)| prior == label || key == value)
            {
                return None;
            }
        }
        Some(Self { link, title: title.to_owned(), options, target })
    }

    fn card(&self) -> Ask {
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

#[derive(Clone, Default, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub(super) struct Feed {
    pub projects: BTreeMap<String, String>,
    pub pending: Vec<Pending>,
}

#[derive(Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub(super) struct Pending {
    pub thread: Thread,
    pub since: Option<i64>,
    pub marker: Option<String>,
    pub plan: bool,
}

pub(super) fn timestamp(value: &Value) -> Option<i64> {
    Some(value.as_str()?.parse::<jiff::Timestamp>().ok()?.as_millisecond())
}

#[derive(Clone)]
struct Entry {
    item: Item,
    since: i64,
    project: String,
    plan: bool,
}

impl Entry {
    fn card(&self, count: usize, now: i64) -> Ask {
        let mut card = self.item.card();
        let minutes = now.saturating_sub(self.since).max(0) / 60_000;
        let age = match minutes {
            0 => "<1m".into(),
            1..60 => format!("{minutes}m"),
            60..1440 => format!("{}h", minutes / 60),
            _ => format!("{}d", minutes / 1440),
        };
        let project: String = self.project.chars().take(10).collect();
        card.from = Some(format!("{project} · {age} · {count}"));
        card
    }
}

fn collect(pending: &[Pending], cache: &mut BTreeMap<String, (Pending, Vec<Item>)>) -> Vec<(Item, Option<i64>, bool)> {
    let mut items = Vec::new();
    let mut previous = std::mem::take(cache);
    for entry in pending {
        let thread = &entry.thread;
        // A change in one project should not refetch every other thread.
        let questions = if entry.plan || thread.requests.is_empty() {
            vec![]
        } else {
            let questions = previous
                .remove(&thread.link)
                .filter(|(old, _)| old == entry)
                .map_or_else(|| native::read(thread), |(_, questions)| questions);
            if !questions.is_empty() {
                cache.insert(thread.link.clone(), (entry.clone(), questions.clone()));
            }
            questions
        };
        if questions.is_empty() {
            let title = if entry.plan {
                format!("Review plan: {}", thread.title)
            } else if thread.title.trim().is_empty() {
                "Open T3".into()
            } else {
                thread.title.clone()
            };
            let item = Item {
                link: thread.link.clone(),
                title,
                options: vec![("Open T3".into(), String::new())],
                target: Target::Open(
                    thread.id.clone(),
                    thread.run.clone(),
                    entry.marker.iter().chain(&thread.requests).cloned().collect(),
                ),
            };
            items.push((item, entry.since, entry.plan));
        } else {
            items.extend(questions.into_iter().map(|item| (item, entry.since, false)));
        }
    }
    items
}

fn queue(feed: &Feed, native: &[(Item, Option<i64>, bool)], workflows: &[Item], previous: &[Entry], now: i64) -> Vec<Entry> {
    let workflow = workflows.iter().map(|item| {
        let since = match &item.target {
            Target::Workflow(raw) => timestamp(&raw["askedAt"]),
            Target::Open(_, _, keys) => keys.first().and_then(|s| s.parse::<jiff::Timestamp>().ok()).map(|t| t.as_millisecond()),
            _ => None,
        };
        (item.clone(), since, false)
    });
    let mut entries: Vec<_> = native
        .iter()
        .cloned()
        .chain(workflow)
        .map(|(item, since, plan)| {
            let since =
                since.filter(|&t| t <= now).or_else(|| previous.iter().find(|e| e.item == item).map(|e| e.since)).unwrap_or(now);
            let project = feed.projects.get(&item.link).filter(|s| !s.is_empty()).cloned().unwrap_or_else(|| "T3".into());
            Entry { item, since, project, plan }
        })
        .collect();
    // Human requests (including desktop-only approvals) precede plan reviews.
    entries.sort_by(|a, b| (a.plan, a.since, &a.item.link).cmp(&(b.plan, b.since, &b.item.link)));
    entries
}

#[cfg(test)]
pub(super) fn preview_cards() -> Vec<Ask> {
    let entry = Entry {
        item: Item::new(
            String::new(), "Which tests should run?",
            ["Unit", "Browser", "Both"].map(|s| (s.into(), s.into())).to_vec(),
            Target::Workflow(Value::Null),
        ).unwrap(),
        since: 0,
        project: "Hub".into(),
        plan: false,
    };
    let card = entry.card(1, 420_000);
    let mut cards = Vec::new();
    for (label, _) in &card.choices {
        cards.push(confirmation(&card, &entry.item, label).unwrap());
    }
    cards.insert(0, card);
    cards
}

fn confirmation(card: &Ask, item: &Item, label: &str) -> Option<Ask> {
    let index = card.choices.iter().position(|(text, _)| text == label)?;
    let selected = &item.options.get(index)?.0;
    let mut choices = vec![("Cancel".into(), None), ("Send".into(), None)];
    // A second press of the same key must never submit.
    if index == 1 {
        choices.swap(0, 1);
    }
    let mut confirm = Ask::new(format!("Send {}? {selected}", index + 1), choices, card.font.clone()).ok()?;
    confirm.inbox = true;
    confirm.from.clone_from(&card.from);
    confirm.ring = card.ring;
    Some(confirm)
}

// An update can arrive between the last input poll and release of the claim.
// Check again after each press, including the final confirmation.
fn interact(
    item: &Item,
    card: &Ask,
    poll: &dyn Fn() -> Option<Answer>,
    mut show: impl FnMut(&Ask) -> anyhow::Result<Answer>,
) -> anyhow::Result<Answer> {
    let answer = show(card)?;
    let Answer::Chose(label) = &answer else { return Ok(answer) };
    if poll().is_some() {
        return Ok(Answer::Cancelled);
    }
    if matches!(item.target, Target::Open(..)) {
        return Ok(answer);
    }
    let Some(confirm) = confirmation(card, item, label) else { return Ok(Answer::Dismissed) };
    match show(&confirm)? {
        Answer::Chose(key) if key == "Send" => Ok(poll().unwrap_or(answer)),
        Answer::Chose(_) => Ok(Answer::Dismissed),
        other => Ok(other),
    }
}

fn poll_updates(receiver: &mpsc::Receiver<Vec<Entry>>, entries: &mut Vec<Entry>, item: &Item) -> Option<Answer> {
    loop {
        match receiver.try_recv() {
            Ok(new) => {
                *entries = new;
                if !contains(entries, item) {
                    return Some(Answer::Cancelled);
                }
            }
            Err(mpsc::TryRecvError::Disconnected) => return Some(Answer::Cancelled),
            Err(mpsc::TryRecvError::Empty) => return None,
        }
    }
}

fn now() -> i64 {
    jiff::Timestamp::now().as_millisecond()
}

fn contains(entries: &[Entry], item: &Item) -> bool {
    entries.iter().any(|e| &e.item == item)
}

pub(super) fn spawn(config: &masterhub_core::config::Config) -> std::io::Result<Sender<Feed>> {
    let font = config.font.clone();
    let ring = config.status.attention;
    let (sender, threads) = mpsc::channel::<Feed>();
    let (updates, receiver) = mpsc::channel::<Vec<Entry>>();
    std::thread::Builder::new().name("t3-questions".into()).spawn(move || {
        let mut active = Feed::default();
        let mut cache = BTreeMap::new();
        let mut native = vec![];
        let mut workflow = vec![];
        let mut entries = vec![];
        let mut next = Instant::now();
        loop {
            match threads.recv_timeout(next.saturating_duration_since(Instant::now())) {
                Ok(incoming) => {
                    if incoming == active {
                        continue;
                    }
                    if incoming.pending != active.pending {
                        native = collect(&incoming.pending, &mut cache);
                    }
                    active = incoming;
                }
                Err(mpsc::RecvTimeoutError::Disconnected) => return,
                Err(mpsc::RecvTimeoutError::Timeout) => {}
            }
            if Instant::now() >= next {
                next = Instant::now() + Duration::from_secs(15);
                workflow = workflows().unwrap_or_default();
            }
            entries = queue(&active, &native, &workflow, &entries, now());
            if updates.send(entries.clone()).is_err() {
                return;
            }
        }
    })?;
    std::thread::Builder::new().name("t3-inbox".into()).spawn(move || {
        let mut handled = Vec::new();
        while let Ok(mut entries) = receiver.recv() {
            loop {
                handled.retain(|item| contains(&entries, item));
                let mut pending = entries.iter().filter(|entry| !handled.contains(&entry.item));
                let Some(entry) = pending.next() else { break };
                let item = entry.item.clone();
                let mut card = entry.card(1 + pending.count(), now());
                card.font = font.clone();
                card.ring = ring;
                // Keep both selection and confirmation attached to this exact request.
                // Even a temporary removal invalidates the current interaction.
                let current = std::cell::RefCell::new(&mut entries);
                let poll = || poll_updates(&receiver, &mut current.borrow_mut(), &item);
                let Ok(answer) = interact(&item, &card, &poll, |view| ask::run(view, &poll, &|| {})) else { break };
                if answer == Answer::Cancelled {
                    if contains(&entries, &item) {
                        break;
                    }
                    continue;
                }
                if let Answer::Chose(label) = answer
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
        let card = item.card();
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

    #[test]
    fn blockers_precede_plans_with_project_age_and_stable_first_seen() {
        let mut raw = sample();
        raw["askedAt"] = "2026-01-01T00:00:00Z".into();
        raw["request"]["choices"] = json!([]);
        let desktop = workflow_card(&raw).unwrap();
        let mut feed = Feed::default();
        feed.projects.insert(desktop.link.clone(), "Compiler".into());
        let now = timestamp(&raw["askedAt"]).unwrap() + 7 * 60_000;
        let mut plan = desktop.clone();
        plan.title = "Plan".into();
        let native = [(plan.clone(), Some(now - 900_000), true)];
        let questions = [workflow(&sample()).unwrap(), desktop.clone()];
        let entries = queue(&feed, &native, &questions, &[], now);
        assert_eq!(entries[0].item, desktop);
        assert_eq!(entries[2].item, plan);
        let card = entries[0].card(3, now);
        assert_eq!(card.from.as_deref(), Some("Compiler · 7m · 3"));
        assert_eq!(card.link.as_deref(), Some("t3code://threads/env/thread%3A1"));
        let updated = queue(&feed, &native, &questions, &entries, now + 120_000);
        assert_eq!(updated[1].since, now);
        assert_eq!(updated[1].card(2, now + 120_000).from.as_deref(), Some("Compiler · 2m · 2"));
    }

    #[test]
    fn incoming_priority_never_retargets_an_active_card() {
        let item = workflow(&sample()).unwrap();
        let mut raw = sample();
        raw["askedAt"] = "2026-01-01T00:00:00Z".into();
        let urgent = workflow(&raw).unwrap();
        let mut entries = vec![];
        let (tx, rx) = mpsc::channel();
        tx.send(queue(&Feed::default(), &[], &[item.clone(), urgent.clone()], &[], now())).unwrap();
        assert_eq!(poll_updates(&rx, &mut entries, &item), None);
        assert_eq!(entries[0].item, urgent);
        tx.send(vec![entries[0].clone()]).unwrap();
        tx.send(entries.clone()).unwrap();
        assert_eq!(poll_updates(&rx, &mut entries, &item), Some(Answer::Cancelled));
    }

    #[test]
    fn verbose_choices_stay_on_desktop() {
        let mut raw = sample();
        raw["request"]["choices"] = json!(["X".repeat(37)]);
        let item = workflow_card(&raw).unwrap();
        let card = item.card();
        assert!(card.link.is_some());
        assert!(matches!(item.target, Target::Open(..)));
        assert_eq!(card.choices[0].0, "1 Open T3");
    }

    #[test]
    fn sending_needs_a_different_key_and_a_still_current_request() {
        let item = workflow(&sample()).unwrap();
        let card = item.card();
        for (index, (label, _)) in card.choices.iter().enumerate() {
            let confirm = confirmation(&card, &item, label).unwrap();
            assert_ne!(confirm.choices[index].0, "Send");
            assert!(confirm.question.contains(&item.options[index].0));
            for (key, stale, expected) in [
                ("Cancel", false, Answer::Dismissed),
                ("Send", true, Answer::Cancelled),
                ("Send", false, Answer::Chose(label.clone())),
            ] {
                let changed = std::cell::Cell::new(false);
                let mut answers = [label.as_str(), key].into_iter();
                let result = interact(&item, &card, &|| changed.get().then_some(Answer::Cancelled), |_| {
                    let choice = answers.next().unwrap();
                    changed.set(stale && choice == "Send");
                    Ok(Answer::Chose(choice.into()))
                })
                .unwrap();
                assert_eq!(result, expected);
            }
        }
    }
}
