//! Presentation hints only. A title never authorizes an action or supplies a URL.
use super::{Entry, State};

#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub(super) enum Focus {
    Input,
    Repair,
    Review,
    Tests,
    Coding,
    Other,
}

impl Focus {
    pub(super) fn label(self) -> &'static str {
        match self {
            Self::Input => "Input",
            Self::Repair => "Fix",
            Self::Review => "Review",
            Self::Tests => "Tests",
            Self::Coding => "Coding",
            Self::Other => "Auto",
        }
    }
}

impl Entry {
    pub(super) fn focus(&self) -> Focus {
        match self.state {
            State::Waiting => Focus::Input,
            State::Blocked if self.pr => Focus::Review,
            State::Failed | State::Conflict | State::Blocked => Focus::Repair,
            _ if self.pr => Focus::Review,
            State::Running => {
                let title = self.title.to_ascii_lowercase();
                let mut words = title.split(|c: char| !c.is_ascii_alphanumeric());
                if words
                    .clone()
                    .any(|w| matches!(w, "review" | "reviews" | "reviewing"))
                {
                    Focus::Review
                } else if words
                    .any(|w| matches!(w, "ci" | "test" | "tests" | "testing" | "pytest" | "vitest"))
                {
                    Focus::Tests
                } else {
                    Focus::Coding
                }
            }
            _ => Focus::Other,
        }
    }
}
