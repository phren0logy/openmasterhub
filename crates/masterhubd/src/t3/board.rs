use super::linux::valid_id;
use masterhub_core::ipc::TARGET_DIAL;
use masterhub_core::render::LiveData;
use masterhub_proto::Rgb;
use serde::{Deserialize, Serialize};
use serde_json::Value;
use sha2::{Digest, Sha256};
use std::collections::{BTreeMap, BTreeSet};
use std::path::Path;
use std::time::{Duration, Instant};

pub const PAGE: &str = "T3";
mod source;
#[cfg(test)]
mod tests;
#[cfg(test)]
mod preview;
const BLUE: Rgb = Rgb::new(122, 162, 247);
const GREEN: Rgb = Rgb::new(158, 206, 106);
const RED: Rgb = Rgb::new(247, 118, 142);
const GOLD: Rgb = Rgb::new(224, 175, 104);
const PURPLE: Rgb = Rgb::new(187, 154, 247);
const DIM: Rgb = Rgb::new(135, 148, 180);

#[derive(Clone, Copy, Debug, Eq, Ord, PartialEq, PartialOrd, Serialize, Deserialize)]
enum State {
    Waiting,
    Failed,
    Changes,
    Conflict,
    Blocked,
    Approved,
    Passed,
    Finished,
    Running,
    Idle,
}

impl State {
    fn color(self) -> Rgb {
        match self {
            Self::Waiting | Self::Blocked => GOLD,
            Self::Failed | Self::Changes | Self::Conflict => RED,
            Self::Approved | Self::Passed | Self::Finished => GREEN,
            Self::Running => BLUE,
            Self::Idle => DIM,
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
struct Entry {
    id: String,
    project: String,
    link: String,
    parent: Option<String>,
    title: String,
    detail: String,
    subtitle: String,
    state: State,
    version: String,
    time: i64,
    pr: bool,
    settled: bool,
}

fn timestamp(value: &Value) -> i64 {
    value.as_str().and_then(|text| text.parse::<jiff::Timestamp>().ok()).map_or(0, |time| time.as_millisecond())
}

fn clean(text: &str) -> String {
    text.split_whitespace().collect::<Vec<_>>().join(" ").chars().take(120).collect()
}

fn pr_state(snapshot: &Value) -> (State, String, String) {
    let checks = match snapshot["checksState"].as_str() {
        Some("passing") => "Pass",
        Some("failing") => "Fail",
        Some("pending") => "Run",
        _ => "?",
    };
    let review = match snapshot["reviewDecision"].as_str() {
        Some("changes-requested") => "Edit",
        Some("approved") => "OK",
        Some("review-required") => "Review",
        _ => "-",
    };
    let merge = match snapshot["mergeability"].as_str() {
        _ if snapshot["isDraft"] == true => "Draft",
        Some("mergeable") => "Clean",
        Some("conflicting" | "conflicts" | "conflict") => "Conflict",
        _ => "?",
    };
    let (state, detail) = match (checks, review, merge) {
        ("Fail", _, _) => (State::Failed, "CI fail"),
        (_, "Edit", _) => (State::Changes, "Changes"),
        (_, _, "Conflict") => (State::Conflict, "Conflict"),
        (_, _, "Draft") => (State::Idle, "Draft"),
        ("Run", _, _) => (State::Running, "CI runs"),
        (_, "Review", _) => (State::Blocked, "Review"),
        ("Pass", "OK", "Clean") => (State::Approved, "Ready*"),
        ("Pass", _, _) => (State::Passed, "CI pass"),
        (_, "OK", _) => (State::Approved, "Approved"),
        _ => (State::Idle, "Open"),
    };
    (state, detail.into(), format!("{checks} / {review} / {merge}"))
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Feed {
    #[serde(default)]
    environment: Option<String>,
    projects: BTreeMap<String, String>,
    entries: Vec<Entry>,
}

impl Feed {
    pub(super) fn valid_links(&self) -> bool {
        self.entries.iter().all(|entry| super::companion::valid_link(&entry.link, (!entry.pr).then_some(&entry.id)))
    }

    pub(crate) fn parse(data: &Value, env: &str, now: i64) -> Option<Self> {
        if !valid_id(env) || data["schemaVersion"] != 2 {
            return None;
        }
        let projects: BTreeMap<_, _> = data["projects"]
            .as_array()?
            .iter()
            .filter_map(|project| Some((project["id"].as_str()?.to_owned(), clean(project["title"].as_str()?))))
            .collect();
        let mut entries = Vec::new();
        let mut pulls = BTreeMap::new();
        let mut seen = BTreeSet::new();
        for row in data["threads"].as_array()? {
            let (Some(id), Some(project), Some(title)) = (row["id"].as_str(), row["projectId"].as_str(), row["title"].as_str())
            else {
                continue;
            };
            if !valid_id(id)
                || !row["archivedAt"].is_null()
                || !row["deletedAt"].is_null()
                || timestamp(&row["snoozedUntil"]) > now
                || !seen.insert(id)
            {
                continue;
            }
            let settled = !row["settledAt"].is_null();
            let parent = (row["lineage"]["relationshipToParent"] == "subagent")
                .then(|| row["lineage"]["parentThreadId"].as_str())
                .flatten()
                .map(str::to_owned);
            let (state, detail) = match row["status"].as_str() {
                _ if !row["pendingRuntimeRequest"].is_null() || row["hasActionableProposedPlan"] == true => {
                    (State::Waiting, "Input")
                }
                Some("failed") => (State::Failed, "Failed"),
                _ if row["blockedOnThreadWait"] == true => (State::Blocked, "Blocked"),
                Some("waiting" | "running" | "pending") => (State::Running, "Working"),
                Some("completed") => (State::Finished, "Done"),
                Some("interrupted" | "cancelled") => (State::Idle, "Stopped"),
                _ => (State::Idle, "Idle"),
            };
            let link = format!("t3code://threads/{env}/{}", id.replace('%', "%25").replace(':', "%3A"));
            let time = timestamp(&row["updatedAt"]);
            let entry = Entry {
                id: id.into(),
                project: project.into(),
                link,
                parent,
                title: clean(title),
                detail: detail.into(),
                state,
                subtitle: format!("{} · {detail}", row["providerInstanceId"].as_str().unwrap_or("T3")),
                version: format!(
                    "{state:?}:{}:{}:{}",
                    row["latestRunId"], row["pendingRuntimeRequest"]["requestId"], row["pendingRuntimeRequest"]["id"]
                ),
                time,
                pr: false,
                settled,
            };
            if !settled && let Some(list) = row["pullRequests"].as_array() {
                for pr in list {
                    let snapshot = &pr["snapshot"];
                    let (Some(repo), Some(number)) = (pr["repository"].as_str(), pr["number"].as_u64()) else { continue };
                    let key = format!("pr/{}/{repo}/{number}", pr["host"].as_str().unwrap_or("github.com"));
                    let synced = timestamp(&snapshot["syncedAt"]);
                    if pulls.get(&key).is_some_and(|(prior, _)| *prior >= synced) {
                        continue;
                    }
                    let (state, detail, subtitle) = pr_state(snapshot);
                    pulls.insert(
                        key.clone(),
                        (
                            synced,
                            (snapshot["state"] == "open").then(|| Entry {
                                id: key,
                                title: format!("#{number} {}", repo.rsplit('/').next().unwrap_or(repo)),
                                version: format!("{state:?}:{subtitle}"),
                                time: timestamp(&snapshot["updatedAt"]).max(synced),
                                detail,
                                subtitle,
                                state,
                                pr: true,
                                parent: None,
                                ..entry.clone()
                            }),
                        ),
                    );
                }
            }
            entries.push(entry);
        }
        let mut active: BTreeSet<String> = entries.iter().filter(|entry| !entry.settled).map(|entry| entry.id.clone()).collect();
        let parents: BTreeMap<_, _> =
            entries.iter().filter_map(|entry| Some((entry.id.clone(), entry.parent.clone()?))).collect();
        for id in active.clone() {
            let mut current = &id;
            while let Some(parent) = parents.get(current) {
                if !active.insert(parent.clone()) {
                    break;
                }
                current = parent;
            }
        }
        entries.retain(|entry| {
            active.contains(&entry.id)
                || (entry.time >= now - 86_400_000 && entry.parent.as_ref().is_some_and(|id| active.contains(id)))
        });
        entries.extend(pulls.into_values().filter_map(|(_, entry)| entry));
        entries.sort_by_key(|entry| (entry.settled, entry.state, std::cmp::Reverse(entry.time)));
        Some(Self { environment: Some(env.into()), projects, entries })
    }
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
struct History {
    away: bool,
    #[serde(default)]
    initialized: bool,
    observations: BTreeMap<String, (String, bool, i64)>,
    #[serde(default)]
    missing_since: BTreeMap<String, i64>,
}

fn digest(text: &str) -> String {
    format!("{:x}", Sha256::digest(text.as_bytes()))
}

impl History {
    fn load(path: Option<&Path>) -> Self {
        path.and_then(|path| std::fs::read(path).ok()).and_then(|bytes| serde_json::from_slice(&bytes).ok()).unwrap_or_default()
    }

    fn save(&self, path: Option<&Path>) {
        save_json(self, path);
    }

    fn update(&mut self, feed: &Feed, now: i64) {
        let mut next = BTreeMap::new();
        for entry in feed.entries.iter().filter(|entry| !entry.settled) {
            let id = digest(&entry.id);
            let version = digest(&entry.version);
            let prior = self.observations.get(&id);
            let significant = !matches!(entry.state, State::Running | State::Idle);
            let (unread, time) = match prior {
                Some((old, unread, time)) if old == &version => (*unread, *time),
                Some(_) => (significant, now),
                None => (significant && (entry.state <= State::Blocked || self.away || self.initialized), entry.time),
            };
            self.missing_since.remove(&id);
            next.insert(id, (version, unread, time));
        }
        // A transient empty snapshot or snooze must not resurrect a read item.
        for (id, old) in std::mem::take(&mut self.observations) {
            if next.contains_key(&id) {
                continue;
            }
            if *self.missing_since.entry(id.clone()).or_insert(now) > now - 7 * 86_400_000 {
                next.insert(id, old);
            } else {
                self.missing_since.remove(&id);
            }
        }
        self.observations = next;
        self.initialized = true;
    }

    fn unread(&self, entry: &Entry) -> Option<i64> {
        self.observations.get(&digest(&entry.id)).filter(|(_, unread, _)| *unread).map(|(_, _, time)| *time)
    }
}

#[derive(Clone, Copy, Default, PartialEq, Eq, Debug)]
enum Mode {
    #[default]
    Radar,
    Pulls,
    CatchUp,
    Tree,
}

#[derive(Default)]
#[cfg_attr(test, derive(Clone))]
pub struct Board {
    feed: Feed,
    online: bool,
    history: History,
    mode: Mode,
    project: Option<String>,
    path: Vec<String>,
    selected: Option<String>,
    rows: Vec<usize>,
    smart: Option<usize>,
    tiles: Vec<LiveData>,
    dial: Option<LiveData>,
    // Only explicit browsing schedules navigation. Feed updates must never steal focus.
    preview: Option<(Instant, String, String)>,
}

#[derive(PartialEq, Debug)]
pub enum Action {
    Back,
    Open { link: String, id: String },
    Refresh,
    Ignore,
}

fn tile(title: &str, detail: &str, accent: Rgb, selected: bool) -> LiveData {
    LiveData::Tile { title: title.into(), detail: detail.into(), accent, selected }
}

impl Board {
    pub fn new(path: Option<&Path>) -> Self {
        Self { history: History::load(path), ..Self::default() }
    }

    pub fn update(&mut self, feed: Option<Feed>, path: Option<&Path>) {
        self.online = feed.is_some();
        if !self.online {
            self.preview = None;
        }
        if let Some(data) = feed {
            let prior = self.history.clone();
            self.history.update(&data, jiff::Timestamp::now().as_millisecond());
            if self.history != prior {
                self.history.save(path);
            }
            self.feed = data;
            if !self.projects().contains(&self.project) {
                self.project = None;
            }
            self.path.truncate(self.path.iter().take_while(|id| self.feed.entries.iter().any(|entry| &entry.id == *id)).count());
        }
        self.rebuild();
    }

    pub fn display(&self, index: u8) -> Option<&LiveData> {
        if index == TARGET_DIAL { self.dial.as_ref() } else { self.tiles.get(index as usize) }
    }

    fn projects(&self) -> Vec<Option<String>> {
        let mut ids: Vec<_> = self
            .feed
            .entries
            .iter()
            .filter(|entry| !entry.settled)
            .map(|entry| entry.project.clone())
            .collect::<BTreeSet<_>>()
            .into_iter()
            .collect();
        ids.sort_by_key(|id| self.feed.projects.get(id));
        std::iter::once(None).chain(ids.into_iter().map(Some)).collect()
    }

    fn cursor(&self) -> usize {
        self.rows.iter().position(|&index| Some(&self.feed.entries[index].id) == self.selected.as_ref()).unwrap_or(0)
    }

    fn select(&mut self, position: usize) {
        self.selected = self.rows.get(position).map(|&index| self.feed.entries[index].id.clone());
    }

    fn rebuild(&mut self) {
        let entries = &self.feed.entries;
        let scoped =
            entries.iter().enumerate().filter(|(_, entry)| self.project.as_ref().is_none_or(|project| project == &entry.project));
        let ids: BTreeSet<_> = scoped.clone().filter(|(_, entry)| !entry.pr).map(|(_, entry)| &entry.id).collect();
        let parents: BTreeMap<_, usize> =
            scoped.clone().filter_map(|(_, entry)| entry.parent.as_ref()).fold(BTreeMap::new(), |mut counts, id| {
                *counts.entry(id).or_default() += 1;
                counts
            });
        let active = scoped.clone().filter(|(_, entry)| !entry.settled);
        let radar = active.clone().filter(|(_, entry)| !entry.pr);
        let pulls = active.clone().filter(|(_, entry)| entry.pr);
        let mut unread: Vec<_> = active.clone().filter_map(|(index, entry)| Some((index, self.history.unread(entry)?))).collect();
        self.smart =
            unread.iter().min_by_key(|(index, time)| (entries[*index].state, std::cmp::Reverse(*time))).map(|(index, _)| *index);
        unread.sort_by_key(|(_, time)| std::cmp::Reverse(*time));
        self.rows = match self.mode {
            Mode::Radar => radar.clone().map(|(index, _)| index).collect(),
            Mode::Pulls => pulls.clone().map(|(index, _)| index).collect(),
            Mode::CatchUp => unread.iter().map(|(index, _)| *index).collect(),
            Mode::Tree => scoped
                .clone()
                .filter(|(_, entry)| {
                    !entry.pr
                        && match self.path.last() {
                            Some(id) => entry.parent.as_ref() == Some(id),
                            None => {
                                entry.parent.as_ref().is_none_or(|parent| !ids.contains(parent))
                                    && parents.contains_key(&entry.id)
                            }
                        }
                })
                .map(|(index, _)| index)
                .collect(),
        };
        if !self.rows.iter().any(|&index| Some(&entries[index].id) == self.selected.as_ref()) {
            self.selected = None;
        }
        if let Some((_, id, link)) = &self.preview
            && (self.selected.as_ref() != Some(id) || entries[self.rows[self.cursor()]].link != *link)
        {
            self.preview = None;
        }
        let cursor = self.cursor();
        let start = cursor / 5 * 5;
        let project =
            self.project.as_ref().and_then(|id| self.feed.projects.get(id)).map(String::as_str).unwrap_or("All projects");
        let count = |state| radar.clone().filter(|(_, entry)| entry.state == state).count();
        let waiting = count(State::Waiting);
        let blocked = count(State::Blocked) + count(State::Failed);
        let working = count(State::Running);
        let done = count(State::Finished);
        let mut tiles = vec![
            tile("Back", "Main", DIM, false),
            tile("Radar", &radar.clone().count().to_string(), BLUE, self.mode == Mode::Radar),
            tile("PRs", &pulls.count().to_string(), PURPLE, self.mode == Mode::Pulls),
            tile("Catch up", &unread.len().to_string(), GOLD, self.mode == Mode::CatchUp),
            tile("Tree", &format!("{} group{}", parents.len(), if parents.len() == 1 { "" } else { "s" }), GREEN, self.mode == Mode::Tree),
        ];
        for slot in start..start + 5 {
            let face = if let Some(&index) = self.rows.get(slot) {
                let entry = &entries[index];
                let detail = if self.mode == Mode::Tree
                    && let Some(children) = parents.get(&entry.id)
                {
                    format!("{children} sub")
                } else {
                    entry.detail.clone()
                };
                tile(&entry.title, &detail, entry.state.color(), self.selected.is_some() && slot == cursor)
            } else {
                tile("", "", DIM, false)
            };
            tiles.push(face);
        }
        let pages = self.rows.len().div_ceil(5).max(1);
        let page = if self.mode == Mode::CatchUp {
            format!("{}/{}", (cursor + 1).min(self.rows.len()), self.rows.len())
        } else {
            format!("{}/{pages}", cursor / 5 + 1)
        };
        tiles.extend([
            self.smart.map_or_else(
                || tile("Return", "Clear", DIM, false),
                |index| tile("Return", &entries[index].detail, entries[index].state.color(), true),
            ),
            if self.history.away { tile("I'm back", "Away", GOLD, true) } else { tile("Away", "Start", DIM, false) },
            if self.path.is_empty() {
                tile("All", project, PURPLE, self.project.is_some())
            } else {
                tile("Up", "Parent", PURPLE, true)
            },
            tile("Prev", &page, DIM, false),
            tile("Next", &page, DIM, false),
        ]);
        let card = |caption: &str, name: &str, sub: &str, ring| LiveData::Card {
            caption: caption.into(),
            name: name.into(),
            sub: sub.into(),
            ring,
        };
        self.dial = Some(if !self.online {
            card("T3 offline", "Last view", "Waiting to reconnect", RED)
        } else if self.selected.is_some() {
            let entry = &entries[self.rows[cursor]];
            let caption = if self.mode == Mode::CatchUp {
                let time = self
                    .history
                    .unread(entry)
                    .and_then(|time| jiff::Timestamp::from_millisecond(time).ok())
                    .map(|stamp| stamp.to_zoned(jiff::tz::TimeZone::system()).strftime("%H:%M").to_string())
                    .unwrap_or_default();
                format!("Catch up · {time}")
            } else if entry.pr {
                format!("PR cache · {}/{}", cursor + 1, self.rows.len())
            } else {
                format!(
                    "{} · {}/{}",
                    self.feed.projects.get(&entry.project).map_or("T3", String::as_str),
                    cursor + 1,
                    self.rows.len()
                )
            };
            card(&caption, &entry.title, &entry.subtitle, entry.state.color())
        } else {
            match self.mode {
                Mode::Radar => LiveData::Radar {
                    project: project.into(),
                    counts: [working, waiting, done, blocked],
                    colors: [BLUE, GOLD, GREEN, RED],
                    ring: if waiting > 0 {
                        GOLD
                    } else if blocked > 0 {
                        RED
                    } else {
                        BLUE
                    },
                },
                Mode::Pulls => card(project, &format!("{} open", self.rows.len()), "Cached CI / review / merge", PURPLE),
                Mode::CatchUp => card(project, &format!("{} new", unread.len()), "Newest first", GOLD),
                Mode::Tree => card(
                    project,
                    self.path
                        .last()
                        .and_then(|id| entries.iter().find(|entry| &entry.id == id))
                        .map_or("Delegates", |entry| entry.title.as_str()),
                    &format!("{} threads", self.rows.len()),
                    GREEN,
                ),
            }
        });
        self.tiles = tiles;
    }

    // A PR can migrate to another publisher without changing its visible label.
    pub fn binding(&self, target: u8) -> Option<String> {
        let row = match target {
            5..=9 => *self.rows.get(self.cursor() / 5 * 5 + usize::from(target - 5))?,
            10 => self.smart?,
            TARGET_DIAL => {
                let id = self.selected.as_ref().or_else(|| self.path.last())?;
                self.feed.entries.iter().position(|entry| &entry.id == id)?
            }
            _ => return None,
        };
        let entry = &self.feed.entries[row];
        self.online.then(|| format!("{} {}", entry.id, entry.link))
    }

    fn open(&self, index: usize) -> Action {
        if !self.online {
            return Action::Ignore;
        }
        let entry = &self.feed.entries[index];
        Action::Open { link: entry.link.clone(), id: entry.id.clone() }
    }

    pub fn acknowledge(&mut self, id: &str, path: Option<&Path>) {
        if let Some((_, unread, _)) = self.history.observations.get_mut(&digest(id)) {
            *unread = false;
            self.history.save(path);
            self.rebuild();
        }
    }

    pub fn preview_deadline(&self) -> Option<Instant> {
        self.preview.as_ref().map(|p| p.0)
    }

    /// Consume a single settled selection. Opening for context does not mark it read.
    pub fn take_preview(&mut self, now: Instant) -> Option<String> {
        if now < self.preview_deadline()? {
            return None;
        }
        let (_, id, link) = self.preview.take()?;
        let entry = self.feed.entries.get(*self.rows.get(self.cursor())?)?;
        (self.online && self.mode == Mode::CatchUp && self.selected.as_ref() == Some(&id)
            && entry.id == id && entry.link == link && self.history.unread(entry).is_some()).then_some(link)
    }

    fn switch(&mut self, mode: Mode) {
        self.mode = mode;
        self.selected = None;
        self.path.clear();
    }

    pub fn input(&mut self, control: &str, index: u8, event: &str, path: Option<&Path>) -> Action {
        if event != "up" {
            self.preview = None;
        }
        let catch = (control, index, event) == ("key", 3, "down");
        let browse = matches!((control, index, event),
            ("key", 13 | 14, "down") | ("roller", 1, "away" | "toward") | ("dial", _, "cw" | "ccw"));
        match (control, index, event) {
            ("key", 0, "down") => {
                self.switch(Mode::Radar);
                self.project = None;
                self.rebuild();
                return Action::Back;
            }
            ("key", 1, "down") => self.switch(Mode::Radar),
            ("key", 2, "down") => self.switch(Mode::Pulls),
            ("key", 3, "down") => self.switch(Mode::CatchUp),
            ("key", 4, "down") => self.switch(Mode::Tree),
            ("key", 5..=9, "down") => {
                let position = self.cursor() / 5 * 5 + usize::from(index - 5);
                let Some(&row) = self.rows.get(position) else { return Action::Ignore };
                let entry = &self.feed.entries[row];
                if self.mode == Mode::Tree
                    && !self.path.contains(&entry.id)
                    && self.feed.entries.iter().any(|child| {
                        child.parent.as_ref() == Some(&entry.id)
                            && self.project.as_ref().is_none_or(|project| project == &child.project)
                    })
                {
                    self.path.push(entry.id.clone());
                    self.selected = None;
                } else {
                    return self.open(row);
                }
            }
            ("key", 10, "down") => return self.smart.map_or(Action::Ignore, |row| self.open(row)),
            ("key", 11, "down") => {
                self.history.away = !self.history.away;
                if self.history.away {
                    for (_, unread, _) in self.history.observations.values_mut() {
                        *unread = false;
                    }
                } else {
                    self.project = None;
                    self.switch(Mode::CatchUp);
                }
                self.history.save(path);
            }
            ("key", 12, "down") => {
                if self.path.pop().is_none() {
                    self.project = None;
                }
                self.selected = None;
            }
            ("key", 13 | 14, "down") if self.mode == Mode::CatchUp => {
                let next = index == 14;
                let position = if next && self.selected.is_none() { 0 } else { step(self.cursor(), self.rows.len().max(1), next) };
                self.select(position);
            }
            ("key", 13 | 14, "down") => {
                let pages = self.rows.len().div_ceil(5).max(1);
                let page = step(self.cursor() / 5, pages, index == 14);
                self.select(page * 5);
            }
            ("roller", 0, "away" | "toward") => {
                let projects = self.projects();
                let position = projects.iter().position(|id| id == &self.project).unwrap_or(0);
                self.project = projects[step(position, projects.len(), event == "away")].clone();
                self.selected = None;
                self.path.clear();
            }
            ("roller", 1, "away" | "toward") | ("dial", _, "cw" | "ccw") => {
                let forward = matches!(event, "away" | "cw");
                let position =
                    if self.selected.is_none() && forward { 0 } else { step(self.cursor(), self.rows.len().max(1), forward) };
                self.select(position);
            }
            ("dial", _, "down") => {
                if self.selected.is_none()
                    && let Some(id) = self.path.last()
                    && let Some(index) = self.feed.entries.iter().position(|entry| &entry.id == id)
                {
                    return self.open(index);
                }
                if self.selected.is_none() {
                    self.select(0);
                } else {
                    return self.open(self.rows[self.cursor()]);
                }
            }
            _ => return Action::Ignore,
        }
        self.rebuild();
        if catch && self.online && !self.rows.is_empty() {
            self.select(0);
            self.rebuild();
        }
        if (catch || browse) && self.mode == Mode::CatchUp && self.online
            && let Some(id) = &self.selected
        {
            let entry = &self.feed.entries[self.rows[self.cursor()]];
            let delay = if control == "key" { Duration::ZERO } else { Duration::from_millis(300) };
            self.preview = Some((Instant::now() + delay, id.clone(), entry.link.clone()));
        }
        Action::Refresh
    }
}

fn step(position: usize, count: usize, forward: bool) -> usize {
    if forward { (position + 1) % count } else { (position + count - 1) % count }
}

// Keep the same renderer, font, status colours and light settings on real and virtual hubs.
pub fn render(
    renderer: &masterhub_core::render::Renderer,
    config: &masterhub_core::config::Config,
    data: &LiveData,
    size: u32,
    turn: u16,
) -> anyhow::Result<Vec<u8>> {
    use masterhub_core::config::{Color, Face};
    let status = &config.status;
    let base = config.leds.base.unwrap_or(status.working).0;
    let tint = |color: Rgb| match color {
        BLUE => status.working.0,
        GREEN => status.ready.0,
        RED => status.attention.0,
        GOLD => Rgb::new(status.attention.0.r, status.ready.0.g, status.attention.0.b),
        PURPLE => base,
        _ => color,
    };
    let mut live = data.clone();
    match &mut live {
        LiveData::Tile { accent, .. } => *accent = tint(*accent),
        LiveData::Radar { colors, ring, .. } => {
            *colors = colors.map(tint);
            *ring = tint(*ring);
        }
        LiveData::Card { ring, .. } => *ring = tint(*ring),
        _ => {}
    }
    let face = Face { background: Some(Color(Rgb::new(base.r / 9, base.g / 9, base.b / 9))), ..Default::default() };
    renderer.render(&face, size, None, Some(&live), turn)
}

/// Bounded local activity journal, separate from the controller's read cursor.
/// Neither file needs titles, project names, request text, or navigable links.
#[derive(Default, Serialize, Deserialize)]
pub(crate) struct Activity {
    latest: BTreeMap<String, String>,
    changes: std::collections::VecDeque<(i64, String, State)>,
}

impl Activity {
    fn path() -> Option<std::path::PathBuf> {
        Some(crate::state::default_path()?.with_file_name("t3-activity.json"))
    }
    pub(crate) fn load() -> Self {
        Self::path().and_then(|p| std::fs::read(p).ok()).and_then(|b| serde_json::from_slice(&b).ok()).unwrap_or_default()
    }
    pub(crate) fn print_recent(&self) {
        for (time, id, state) in self.changes.iter().rev().take(30) {
            if let Ok(stamp) = jiff::Timestamp::from_millisecond(*time) {
                println!("{stamp}  {:.10}  {state:?}", id);
            }
        }
    }

    pub(super) fn record(&mut self, feed: &Feed) {
        if self.observe(feed, jiff::Timestamp::now().as_millisecond()) {
            save_json(self, Self::path().as_deref());
        }
    }
    fn observe(&mut self, feed: &Feed, now: i64) -> bool {
        let mut next = BTreeMap::new();
        for entry in feed.entries.iter().filter(|e| !e.settled) {
            let id = digest(&entry.id);
            let version = digest(&entry.version);
            if self.latest.get(&id).is_some_and(|old| old != &version)
                || (!self.latest.contains_key(&id) && entry.state <= State::Blocked)
            {
                self.changes.push_back((now, id.clone(), entry.state));
                if self.changes.len() > 512 {
                    self.changes.pop_front();
                }
            }
            next.insert(id, version);
        }
        if next == self.latest {
            return false;
        }
        self.latest = next;
        true
    }
}
fn save_json(value: &impl Serialize, path: Option<&Path>) {
    let Some(path) = path else { return };
    let tmp = path.with_extension("json.tmp");
    let write = || -> anyhow::Result<()> {
        if let Some(dir) = path.parent() {
            std::fs::create_dir_all(dir)?;
        }
        use std::io::Write;
        use std::os::unix::fs::OpenOptionsExt;
        let mut file = std::fs::OpenOptions::new()
            .write(true)
            .create(true)
            .truncate(true)
            .mode(0o600)
            .custom_flags(libc::O_NOFOLLOW)
            .open(&tmp)?;
        file.write_all(&serde_json::to_vec(value)?)?;
        file.sync_all()?;
        std::fs::rename(tmp, path)?;
        Ok(())
    };
    if let Err(error) = write() {
        log::warn!("saving T3 history: {error}");
    }
}
