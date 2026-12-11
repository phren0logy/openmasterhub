//! The `ask` tool: show a question on the dial and its choices on the top row of keys, and wait
//! for a press. It has no timeout of its own: the question stays up until a key or the dial is
//! pressed, or `poll` ends it (the agent's client answered the same question, cancelled the call
//! or went away). It takes the keys with a live-surface claim on its own connection, so the
//! profile's keys come back as soon as it returns or the process ends.

use std::collections::VecDeque;
use std::io::{BufRead, BufReader};
use std::path::PathBuf;
use std::sync::mpsc::{Receiver, RecvTimeoutError, channel};
use std::time::{Duration, Instant};

use anyhow::{Context, Result, anyhow, bail, ensure};
use interprocess::local_socket::Stream;
use interprocess::local_socket::traits::Stream as _;
use masterhub_core::config::{Color, Face};
use masterhub_core::ipc::{ClaimState, Controls, DisplayImage, Event, Request, RequestMsg, Response, ServerMsg, TARGET_DIAL, write_line};
use masterhub_core::render::{DIAL_SIZE, KEY_SIZE, LiveData, Renderer};

/// Colours for choices that name none.
const PALETTE: [&str; 5] = ["#1f6feb", "#2da44e", "#cf222e", "#8250df", "#bf8700"];
/// Above every ordinary claim, so the question is in front; see [`priority`].
const PRIORITY: i32 = 1_000_000;
pub const MAX_CHOICES: usize = 5;
/// Longer questions cannot fit the dial, and wrapping them on every redraw is slow.
pub const MAX_QUESTION: usize = 300;

/// One question for [`super::Hub::ask`].
pub struct Ask {
    pub question: String,
    /// Label and key colour, top row from the left.
    pub choices: Vec<(String, Color)>,
    pub font: Option<PathBuf>,
    /// The name of the session that asks, shown above the question.
    pub from: Option<String>,
    /// The dial's ring: the config's `attention` colour.
    pub ring: Color,
}

/// How an ask ended.
#[derive(Debug, PartialEq)]
pub enum Answer {
    Chose(String),
    /// The dial was pressed, or the client's form declined: answer in the chat instead.
    Dismissed,
    /// The agent cancelled the call or went away.
    Cancelled,
}

impl Ask {
    pub fn new(question: String, choices: Vec<(String, Option<Color>)>, font: Option<PathBuf>) -> Result<Self> {
        ensure!(!question.trim().is_empty(), "question is empty");
        ensure!(question.chars().count() <= MAX_QUESTION, "the question is too long for the dial; keep it under {MAX_QUESTION} characters");
        ensure!((1..=MAX_CHOICES).contains(&choices.len()), "give 1 to {MAX_CHOICES} choices");
        let choices = choices
            .into_iter()
            .enumerate()
            .map(|(i, (label, color))| {
                ensure!(!label.trim().is_empty(), "choice {i} has no label");
                Ok((label, color.unwrap_or_else(|| Color::parse(PALETTE[i]).expect("palette colour"))))
            })
            .collect::<Result<_>>()?;
        Ok(Self { question, choices, font, from: None, ring: Color::parse("#ff4000").expect("colour") })
    }
}

/// How often [`run`] calls `waiting`, e.g. to send the client a progress notification.
pub const TICK: Duration = Duration::from_secs(10);

/// Ask on the hub. `poll` is called while waiting and ends the ask with its answer; `waiting`
/// is called every [`TICK`].
pub fn run(ask: &Ask, poll: &dyn Fn() -> Option<Answer>, waiting: &dyn Fn()) -> Result<Answer> {
    let stream = Stream::connect(masterhub_core::ipc::socket_name()?).context("the masterhubd service is not running")?;
    let (recv, mut send) = stream.split();
    let (tx, rx) = channel();
    // Ends at the first message after `rx` is dropped (the release's own answer), closing the
    // connection; the service then drops anything this connection still holds.
    std::thread::spawn(move || {
        for line in BufReader::new(recv).lines() {
            let Ok(line) = line else { break };
            if let Ok(msg) = serde_json::from_str::<ServerMsg>(&line)
                && tx.send(msg).is_err()
            {
                break;
            }
        }
    });
    let mut conn = Conn { send: &mut send, rx, kept: VecDeque::new(), next: 1 };
    let keys: Vec<u8> = (0..ask.choices.len() as u8).collect();
    let r = conn.call(Request::Claim {
        name: "Agent question".into(),
        controls: Controls { keys, dial: true, ..Default::default() },
        apps: Vec::new(),
        priority: priority(),
        program: Some("OpenMasterHUB MCP".into()),
    })?;
    let claim = r["claim"].as_u64().ok_or_else(|| anyhow!("the service gave no claim id"))?;
    let answer = wait(&mut conn, ask, claim, poll, waiting);
    let _ = conn.call(Request::Release { claim });
    answer
}

/// Older questions in front: when two agents ask at once, the first stays on the hub until it is
/// answered and the second then takes its place, instead of hiding it. Each tenth of a second of
/// age counts one, from [`PRIORITY`] up.
fn priority() -> i32 {
    priority_at(std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.as_millis() as u64 / 100))
}

/// [`priority`] at `tenths` of a second since the Unix epoch: counts down from `i32::MAX` in
/// 2026, and stays above [`PRIORITY`] for about 6 years; after that the newer question wins.
fn priority_at(tenths: u64) -> i32 {
    let since = i64::try_from(tenths).unwrap_or(i64::MAX).saturating_sub(17_800_000_000);
    let room = i64::from(i32::MAX - PRIORITY);
    PRIORITY + (room - since.clamp(0, room)) as i32
}

fn wait(conn: &mut Conn<'_>, ask: &Ask, claim: u64, poll: &dyn Fn() -> Option<Answer>, waiting: &dyn Fn()) -> Result<Answer> {
    let renderer = Renderer::new(ask.font.as_deref());
    let mut tick = Instant::now() + TICK;
    let mut drawn = false;
    loop {
        if let Some(answer) = poll() {
            return Ok(answer);
        }
        if Instant::now() >= tick {
            waiting();
            tick += TICK;
        }
        let msg = match conn.kept.pop_front().map(Ok).unwrap_or_else(|| conn.rx.recv_timeout(Duration::from_millis(200))) {
            Ok(m) => m,
            Err(RecvTimeoutError::Timeout) => continue,
            Err(RecvTimeoutError::Disconnected) => bail!("lost the masterhubd service"),
        };
        match msg {
            ServerMsg::Event(Event::Claim(c)) if c.claim == claim && !drawn => {
                draw(conn, ask, &renderer, &c)?;
                drawn = true;
            }
            ServerMsg::Event(Event::Input(i)) if i.claim == Some(claim) && i.event == "down" => match i.control.as_str() {
                "key" => {
                    if let Some((label, _)) = ask.choices.get(i.index as usize) {
                        return Ok(Answer::Chose(label.clone()));
                    }
                }
                "dial" => return Ok(Answer::Dismissed),
                _ => {}
            },
            _ => {}
        }
    }
}

fn draw(conn: &mut Conn<'_>, ask: &Ask, renderer: &Renderer, c: &ClaimState) -> Result<()> {
    let white = Color::parse("#ffffff");
    for (i, (label, color)) in ask.choices.iter().enumerate() {
        let face = Face { label: Some(label.clone()), background: Some(*color), text_color: white, ..Default::default() };
        let jpeg = renderer.render(&face, KEY_SIZE, None, None, c.key_turn)?;
        conn.call(Request::Frame { claim: c.claim, target: i as u8, jpeg: DisplayImage::new("", 0, &jpeg).jpeg })?;
    }
    // A card: the asking session's name small on top, the question, a ring in the attention colour.
    let card = LiveData::Question {
        caption: ask.from.clone().unwrap_or_else(|| "Question".into()),
        text: ask.question.clone(),
        ring: ask.ring.0,
    };
    let jpeg = renderer.render(&Face::default(), DIAL_SIZE, None, Some(&card), c.dial_turn)?;
    conn.call(Request::Frame { claim: c.claim, target: TARGET_DIAL, jpeg: DisplayImage::new("", 0, &jpeg).jpeg })?;
    Ok(())
}

/// Requests on the ask's own connection. Events that arrive while waiting for an answer are
/// kept for [`wait`]: the claim's first event can come before the claim's own answer.
struct Conn<'a> {
    send: &'a mut dyn std::io::Write,
    rx: Receiver<ServerMsg>,
    kept: VecDeque<ServerMsg>,
    next: u64,
}

impl Conn<'_> {
    fn call(&mut self, request: Request) -> Result<serde_json::Value> {
        let id = self.next;
        self.next += 1;
        write_line(&mut self.send, &RequestMsg { id, request }).context("sending to masterhubd")?;
        let deadline = Instant::now() + Duration::from_secs(5);
        loop {
            let left = deadline.saturating_duration_since(Instant::now());
            match self.rx.recv_timeout(left).map_err(|_| anyhow!("no answer from masterhubd"))? {
                ServerMsg::Response(Response { id: got, result, error }) if got == id => {
                    return match error {
                        Some(e) => Err(anyhow!(e)),
                        None => Ok(result.unwrap_or_default()),
                    };
                }
                other => self.kept.push_back(other),
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn questions_rank_above_claims_and_older_ones_first() {
        let now = 17_970_000_000;
        assert!(priority_at(now - 1) > priority_at(now), "a tenth of a second apart");
        assert!(priority_at(now) > PRIORITY);
        assert_eq!(priority_at(0), i32::MAX);
        assert_eq!(priority_at(u64::MAX), PRIORITY);
    }
}
