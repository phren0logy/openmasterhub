use super::*;

pub(super) fn pr_state(snapshot: &Value) -> (State, String, String) {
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
        Some("conflicting" | "conflicts" | "conflict") => "Conflict",
        _ if snapshot["isDraft"] == true => "Draft",
        Some("mergeable") => "Clean",
        _ => "?",
    };
    let (state, detail) = match (checks, review, merge) {
        ("Fail", _, _) => (State::Failed, "CI fail"),
        (_, "Edit", _) => (State::Changes, "Changes"),
        (_, _, "Conflict") => (State::Conflict, "Conflict"),
        (_, _, "Draft") => (State::Idle, "Draft"),
        (_, "Review", _) => (State::Blocked, "Review"),
        ("Run", _, _) => (State::Running, "CI runs"),
        ("Pass", "OK", "Clean") => (State::Approved, "Ready*"),
        ("Pass", _, _) => (State::Passed, "CI pass"),
        (_, "OK", _) => (State::Approved, "Approved"),
        _ => (State::Idle, "Open"),
    };
    (
        state,
        detail.into(),
        format!("{checks} / {review} / {merge}"),
    )
}

impl Entry {
    pub(super) fn pr_attention(&self) -> bool {
        self.pr
            && !self.settled
            && (self.new_comments
                || matches!(
                    self.state,
                    State::Failed | State::Conflict | State::Changes | State::Blocked
                ))
    }

    pub(super) fn board_color(&self) -> Rgb {
        if self.new_comments && self.state > State::Blocked {
            GOLD
        } else {
            self.state.color()
        }
    }

    pub(super) fn board_detail(&self) -> String {
        match (self.new_comments, self.state) {
            (true, State::Failed | State::Changes | State::Conflict) => {
                format!("{} +", self.detail)
            }
            (true, _) => "Comments".into(),
            _ => self.detail.clone(),
        }
    }
}

// The watch appends IDs for late arrivals at the same timestamp. Only the
// count is needed, so no comment identifiers leave the snapshot reader.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub(super) struct Remarks {
    started: i64,
    through: i64,
    count: usize,
}

impl Remarks {
    fn parse(watch: &Value) -> Option<Self> {
        let started = timestamp(&watch["startedAt"]);
        let through = timestamp(&watch["remarksThrough"]);
        let ids = watch["remarkIds"].as_array()?;
        let count = ids
            .iter()
            .map(Value::as_str)
            .collect::<Option<BTreeSet<_>>>()?
            .len();
        (started > 0 && through > 0).then_some(Self {
            started,
            through,
            count,
        })
    }
}

pub(super) fn mark_comments(previous: &Feed, feed: &mut Feed, history: &mut History) {
    let prior: BTreeMap<_, _> = previous
        .entries
        .iter()
        .filter(|e| e.remarks.is_some())
        .map(|e| (&e.id, e))
        .collect();
    for entry in &mut feed.entries {
        let (Some(current), Some(old)) = (&entry.remarks, prior.get(&entry.id)) else {
            continue;
        };
        let Some(last) = &old.remarks else { continue };
        if old.link != entry.link || current.started != last.started {
            continue;
        }
        let fresh =
            current.count > 0 && (current.through, current.count) > (last.through, last.count);
        entry.new_comments = fresh || old.new_comments;
        if entry.new_comments
            && let Some((_, unread, time)) = history.observations.get_mut(&digest(&entry.id))
        {
            *unread = true;
            if fresh {
                *time = current.through;
            }
        }
    }
}

pub(super) fn collect(
    pulls: &mut BTreeMap<String, (i64, Option<Entry>)>,
    pr: &Value,
    entry: &Entry,
    now: i64,
) {
    let snapshot = &pr["snapshot"];
    let (Some(repo), Some(number)) = (pr["repository"].as_str(), pr["number"].as_u64()) else {
        return;
    };
    if pr["source"] == "stack-dismissed" || number == 0 {
        return;
    }
    let key = format!(
        "pr/{}/{repo}/{number}",
        pr["host"].as_str().unwrap_or("github.com")
    );
    let synced = timestamp(&snapshot["syncedAt"]);
    // Keep a tombstone for resolved snapshots so an older publisher cannot revive an alert.
    if pulls.get(&key).is_some_and(|(prior, _)| {
        *prior > synced || (*prior == synced && snapshot["state"] == "open")
    }) {
        return;
    }
    let merged = timestamp(&snapshot["mergedAt"]);
    let item = match snapshot["state"].as_str() {
        Some("open") => {
            let (state, detail, subtitle) = pr_state(snapshot);
            Some(Entry {
                version: format!("{state:?}:{subtitle}"),
                time: timestamp(&snapshot["updatedAt"]).max(synced),
                remarks: Remarks::parse(&pr["watch"]),
                state,
                detail,
                subtitle,
                ..entry.clone()
            })
        }
        Some("merged") if merged > 0 && merged <= now && merged > now - 86_400_000 => Some(Entry {
            state: State::Finished,
            settled: true,
            time: merged,
            detail: "Merged".into(),
            subtitle: "Merged in last 24h".into(),
            version: format!("merged:{merged}"),
            ..entry.clone()
        }),
        _ => None,
    };
    let item = item.map(|item| Entry {
        id: key.clone(),
        title: format!(
            "#{number} {}",
            clean(repo.rsplit('/').next().unwrap_or(repo))
        ),
        pr: true,
        parent: None,
        ..item
    });
    pulls.insert(key, (synced, item));
}
