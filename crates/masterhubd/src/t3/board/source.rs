use super::super::companion::valid_link;
use super::{Board, Entry, State, digest, valid_id};
use masterhub_sessions::{MAX_SESSIONS, TreeSession, State as SessionState};
use std::collections::{BTreeMap, BTreeSet};

// T3 allows 1024 bytes. '~' cannot start a native ID, so a compact ID
// never aliases a short native one. Never interpret a compact ID as a URL.
fn source_id(id: &str) -> String {
    if id.len() <= 128 { id.to_owned() } else { format!("~{}", digest(id)) }
}

fn title(text: &str) -> String {
    let mut title = String::new();
    for word in text.split(|c: char| c.is_whitespace() || c.is_control()).filter(|s| !s.is_empty()) {
        if word.contains("://") {
            return "T3 Code".into();
        }
        if !title.is_empty() {
            title.push(' ');
        }
        title.push_str(word);
    }
    if title.is_empty() {
        return "T3 Code".into();
    }
    title.truncate(title.floor_char_boundary(256));
    title
}

type SourceEntries<'a> = (&'a str, Vec<(&'a Entry, SessionState)>);

impl Board {
    // Use the same membership and environment checks for publishing and routing.
    // Older companion frames only identify the environment through their links.
    fn source_entries(&self) -> Option<SourceEntries<'_>> {
        if !self.online {
            return None;
        }
        let mut environment = self.feed.environment.as_deref();
        let mut seen = BTreeSet::new();
        let mut entries = Vec::new();
        for entry in self.feed.entries.iter().filter(|e| !e.pr && !e.settled) {
            if !valid_link(&entry.link, Some(&entry.id)) {
                return None;
            }
            let (env, _) = entry.link.strip_prefix("t3code://threads/")?.split_once('/')?;
            if environment.is_some_and(|known| known != env) {
                return None;
            }
            environment = Some(env);
            let state = match entry.state {
                State::Idle => SessionState::Idle,
                State::Running => SessionState::Running,
                State::Waiting => SessionState::Waiting,
                State::Blocked => SessionState::Blocked,
                State::Failed => SessionState::Failed,
                State::Finished => SessionState::Completed,
                State::Changes | State::Conflict | State::Approved | State::Passed => return None,
            };
            if seen.insert(entry.id.as_str()) {
                entries.push((entry, state));
                if entries.len() == MAX_SESSIONS {
                    break;
                }
            }
        }
        Some((environment.filter(|env| valid_id(env))?, entries))
    }

    pub(crate) fn source(&self) -> Option<(String, Vec<TreeSession>)> {
        let (environment, entries) = self.source_entries()?;
        // Resolve only edges within the published slice. A provider may omit a
        // settled parent or truncate the tree. Break cycles before publication.
        let projects: BTreeMap<_, _> = entries.iter().map(|(e, _)| (&e.id, &e.project)).collect();
        let mut parents = BTreeMap::new();
        for (entry, _) in &entries {
            if let Some(parent) = &entry.parent
                && projects.get(parent) == Some(&&entry.project)
            {
                parents.insert(&entry.id, parent);
            }
        }
        let mut done = BTreeSet::new();
        for (entry, _) in &entries {
            let mut path = BTreeSet::new();
            let mut id = &entry.id;
            while !done.contains(id) {
                if !path.insert(id) {
                    parents.remove(id);
                    break;
                }
                let Some(parent) = parents.get(id) else { break };
                id = parent;
            }
            done.extend(path);
        }
        let sessions = entries
            .into_iter()
            .map(|(entry, state)| TreeSession {
                id: source_id(&entry.id), title: title(&entry.title), state,
                project_id: Some(digest(&entry.project)),
                parent_id: parents.get(&entry.id).map(|id| source_id(id)),
                activity: Some(match state {
                    SessionState::Running => "Working",
                    SessionState::Waiting => "Needs input",
                    SessionState::Blocked => "Dependency",
                    SessionState::Idle => "Idle",
                    SessionState::Completed => "Finished",
                    SessionState::Failed => "Failed",
                }.into()),
            })
            .collect();
        Some((source_id(environment), sessions))
    }

    pub(crate) fn source_link(&self, id: &str) -> Option<String> {
        let (_, entries) = self.source_entries()?;
        entries.into_iter().find(|(entry, _)| source_id(&entry.id) == id).map(|(entry, _)| entry.link.clone())
    }
}
