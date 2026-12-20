//! Linux test-only replay at the decoded report / DeviceCmd boundary.
use super::*;
use anyhow::{Context, Result, ensure};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use std::sync::{OnceLock, mpsc::channel};

// Deliberately closed profile. Scripts never supply actions, paths or config.
const PROFILE: &str = r#"
idle_minutes = 1
long_press_ms = 500
backlight = { keypad = 48, dial = 73 }
[[profile]]
name = "Simulation"
[profile.dial]
cw = { page = "next" }
ccw = { page = "next" }
release = { page = "next" }
[[profile.page]]
name = "First"
[[profile.page.key]]
index = 0
release = { page = "next" }
[[profile.page.key]]
index = 1
label = "Hold"
long_press = { page = "next" }
[[profile.page]]
name = "Second"
[[profile.page.key]]
index = 0
release = { page = "next" }
"#;

#[derive(Clone, Copy, Deserialize, Serialize)]
#[serde(rename_all = "snake_case")]
enum Device {
    Keys,
    Dial,
}

impl Device {
    fn serial(self) -> &'static str {
        match self {
            Self::Keys => "keys",
            Self::Dial => "dial",
        }
    }
}

#[derive(Deserialize, Serialize)]
#[serde(rename_all = "snake_case", deny_unknown_fields)]
enum Step {
    Connect(Device),
    Disconnect(Device),
    Wait(u64),
    Keys {
        down: Vec<usize>,
        #[serde(default)]
        age_ms: u64,
    },
    Button {
        pressed: bool,
        #[serde(default)]
        age_ms: u64,
    },
    Turn {
        clockwise: bool,
    },
    Sleep(bool),
    Claim(u64),
    Frame {
        claim: u64,
        source_key: u8,
    },
    Question(u64),
    Release(u64),
    Complete(u64),
}

struct Simulator {
    hub: Controller,
    workers: BTreeMap<&'static str, Receiver<DeviceCmd>>,
    inputs: Receiver<InputMsg>,
    start: Instant,
    elapsed: u64,
    next_write: u64,
    // A worker disappearing must not invalidate a queued completion.
    pending: BTreeMap<u64, Arc<OnceLock<Instant>>>,
    wake: Option<Receiver<()>>,
}

impl Simulator {
    fn new() -> Self {
        let mut hub = tests::controller(PROFILE);
        let (tx, inputs) = channel();
        *hub.events.input_tap.lock().unwrap() = Some(tx);
        let start = Instant::now();
        hub.simulated_time = Some(start);
        hub.power.deadline = Some(start + Duration::from_secs(60));
        Self {
            hub,
            workers: BTreeMap::new(),
            inputs,
            start,
            elapsed: 0,
            next_write: 1,
            pending: BTreeMap::new(),
            wake: None,
        }
    }

    fn input(&mut self, device: Device, report: InputReport, age: u64) -> Result<()> {
        let captured = self
            .elapsed
            .checked_sub(age)
            .context("input predates replay")?;
        self.hub.handle(Msg::Input {
            serial: device.serial().into(),
            report,
            at: self.start + Duration::from_millis(captured),
        });
        Ok(())
    }

    fn apply(&mut self, step: Step) -> Result<Value> {
        let mut row = json!({"step": step});
        match step {
            Step::Connect(device) => {
                let serial = device.serial();
                ensure!(
                    !self.workers.contains_key(serial),
                    "{serial} already connected"
                );
                let kind = match device {
                    Device::Keys => ModuleKind::Keypad,
                    Device::Dial => ModuleKind::Dial,
                };
                let (commands, rx) = channel();
                self.workers.insert(serial, rx);
                let info = ModuleInfo {
                    kind,
                    serial: serial.into(),
                    path: String::new(),
                    usb_bus: None,
                    usb_ports: None,
                };
                self.hub.handle(Msg::Connected {
                    info,
                    firmware: None,
                    commands,
                    needs_replug: false,
                });
            }
            Step::Disconnect(device) => {
                let serial = device.serial();
                self.workers
                    .remove(serial)
                    .context("already disconnected")?;
                self.hub.handle(Msg::Disconnected {
                    serial: serial.into(),
                });
            }
            Step::Wait(ms) => {
                self.elapsed = self.elapsed.checked_add(ms).context("time overflow")?;
                let now = self
                    .start
                    .checked_add(Duration::from_millis(self.elapsed))
                    .context("invalid time")?;
                self.hub.simulated_time = Some(now);
                self.hub.advance_timers(now);
            }
            Step::Keys { down, age_ms } => {
                let mut state = [false; KEY_COUNT];
                for i in down {
                    *state.get_mut(i).context("key out of range")? = true;
                }
                self.input(Device::Keys, InputReport::Keys(state), age_ms)?;
            }
            Step::Button { pressed, age_ms } => {
                self.input(Device::Dial, InputReport::DialButton { pressed }, age_ms)?
            }
            Step::Turn { clockwise } => {
                let rotation = if clockwise {
                    Rotation::Clockwise
                } else {
                    Rotation::CounterClockwise
                };
                self.input(Device::Dial, InputReport::DialTurn(rotation), 0)?;
            }
            Step::Sleep(sleeping) => {
                let wake = sleeping.then(|| {
                    let (tx, rx) = std::sync::mpsc::sync_channel(1);
                    self.wake = Some(rx);
                    tx
                });
                self.hub.handle(Msg::DisplaySleep(wake));
            }
            Step::Claim(claim) => self.hub.handle(Msg::Claim {
                claim,
                name: "Synthetic surface".into(),
                controls: Controls {
                    keys: vec![5],
                    dial: true,
                    ..Default::default()
                },
                apps: vec![],
                priority: 10,
                pid: None,
                program: None,
            }),
            Step::Frame { claim, source_key } => {
                let jpeg = self
                    .hub
                    .modules
                    .get("keys")
                    .and_then(|m| m.shown.get(&source_key))
                    .context("source key is not displayed")?
                    .clone();
                self.hub.handle(Msg::Frame {
                    claim,
                    target: 5,
                    jpeg,
                });
            }
            Step::Question(claim) => {
                let frame = |serial: &str, target| {
                    self.hub.modules.get(serial)?.shown.get(&target).cloned()
                };
                let key = frame("keys", 1).context("need lit keypad")?;
                let dial = frame("dial", TARGET_DIAL).context("need lit dial")?;
                reliability::question(&mut self.hub, claim, key);
                self.hub.handle(Msg::Frame {
                    claim,
                    target: TARGET_DIAL,
                    jpeg: dial,
                });
            }
            Step::Release(claim) => self.hub.handle(Msg::Release { claim }),
            Step::Complete(id) => {
                let done = self
                    .pending
                    .remove(&id)
                    .context("unknown or completed write")?;
                ensure!(done.set(self.hub.gesture_time()).is_ok(), "already written");
            }
        }
        let mut commands = Vec::new();
        for (serial, rx) in &self.workers {
            for cmd in rx.try_iter() {
                let mut out = match cmd {
                    DeviceCmd::Backlight(level) => json!({"backlight": level}),
                    DeviceCmd::Output(reports) => json!({"reports": reports}),
                    DeviceCmd::Image {
                        target,
                        jpeg,
                        written,
                    } => {
                        let id = written.map(|done| {
                            let id = self.next_write;
                            self.next_write += 1;
                            self.pending.insert(id, done);
                            id
                        });
                        let mut image = json!({"target": format!("{target:?}"), "bytes": jpeg.len(),
                               "sha256": format!("{:x}", Sha256::digest(&*jpeg)), "write": id});
                        if std::env::var_os("MASTERHUB_INCLUDE_JPEG").is_some() {
                            use base64::Engine as _;
                            image["jpeg"] =
                                json!(base64::engine::general_purpose::STANDARD.encode(&*jpeg));
                        }
                        image
                    }
                };
                out["serial"] = json!(serial);
                commands.push(out);
            }
        }
        row["ms"] = json!(self.elapsed);
        row["commands"] = json!(commands);
        row["inputs"] = json!(self.inputs.try_iter().collect::<Vec<_>>());
        row["owner"] = json!(self.hub.claims.owner(Control::Key(5)));
        row["page"] = json!(self.hub.page);
        row["asleep"] = json!(self.hub.power.asleep());
        row["wake"] = json!(self.wake.as_ref().is_some_and(|rx| rx.try_recv().is_ok()));
        row["pending"] = json!(self.pending.keys().collect::<Vec<_>>());
        row["connected"] = json!(self.workers.keys().collect::<Vec<_>>());
        Ok(row)
    }
}

fn replay(script: &str) -> Result<Vec<Value>> {
    let steps: Vec<Step> = serde_json::from_str(script)?;
    let mut sim = Simulator::new();
    steps
        .into_iter()
        .enumerate()
        .map(|(i, step)| sim.apply(step).with_context(|| format!("step {}", i + 1)))
        .collect()
}

#[test]
#[ignore = "explicit local scenario replay"]
fn run_script() -> Result<()> {
    let path = std::env::var_os("MASTERHUB_SCENARIO").context("set MASTERHUB_SCENARIO")?;
    for row in replay(&std::fs::read_to_string(path)?)? {
        println!("{row}");
    }
    Ok(())
}

#[test]
fn late_write_and_queued_press_cannot_answer() -> Result<()> {
    let rows = replay(include_str!(
        "../../../../examples/simulator/reconnect.json"
    ))?;
    assert_eq!(rows[5]["pending"], json!([1, 2, 3]));
    assert_eq!(rows[8]["pending"], json!([3]));
    assert!(rows[..15].iter().all(|row| row["inputs"] == json!([])));
    let accepted: Vec<_> = rows
        .iter()
        .flat_map(|row| row["inputs"].as_array().unwrap())
        .collect();
    assert_eq!(accepted.len(), 2);
    assert_eq!(accepted[0]["control"], "key");
    assert_eq!(accepted[1]["control"], "dial");
    assert!(
        accepted
            .iter()
            .all(|input| input["claim"] == 7 && input["event"] == "down")
    );
    Ok(())
}

#[test]
fn idle_and_monitor_wake_consume_the_gesture() -> Result<()> {
    let rows = replay(include_str!("../../../../examples/simulator/power.json"))?;
    assert_eq!(rows[2]["asleep"], true);
    assert_eq!(rows[3]["asleep"], false);
    assert_eq!(rows[3]["page"], 0);
    assert_eq!(rows[5]["page"], 1);
    assert_eq!(rows[8]["commands"][0]["backlight"], 0);
    assert_eq!(rows[9]["wake"], true);
    assert_eq!(rows[12]["page"], 1);
    assert_eq!(rows[14]["page"], 0);
    Ok(())
}

#[test]
fn reconnect_cancels_hold_and_resets_edges() -> Result<()> {
    let rows = replay(
        r#"[
        {"connect":"keys"}, {"keys":{"down":[1]}}, {"wait":490},
        {"disconnect":"keys"}, {"connect":"keys"}, {"wait":500},
        {"keys":{"down":[1]}}, {"wait":499}, {"wait":1}, {"keys":{"down":[]}}
    ]"#,
    )?;
    assert!(rows[..8].iter().all(|row| row["page"] == 0));
    assert_eq!(rows[8]["page"], 1);
    assert_eq!(rows[9]["page"], 1);
    Ok(())
}

#[test]
fn rejects_invalid_steps_and_external_actions() {
    for script in [
        r#"[{"keys":{"down":[15]}}]"#,
        r#"[{"complete":1}]"#,
        r#"[{"connect":"dial"},{"connect":"dial"}]"#,
        r#"[{"button":{"pressed":true,"age_ms":1}}]"#,
        r#"[{"run_action":"anything"}]"#,
        r#"[{"keys":{"down":[],"command":"anything"}}]"#,
    ] {
        assert!(replay(script).is_err(), "{script}");
    }
}

#[test]
fn stale_surface_frame_and_release_leave_replacement_intact() -> Result<()> {
    let rows = replay(
        r#"[
        {"connect":"keys"}, {"connect":"dial"}, {"claim":10},
        {"frame":{"claim":10,"source_key":1}}, {"release":10},
        {"claim":11}, {"frame":{"claim":11,"source_key":1}},
        {"frame":{"claim":10,"source_key":0}}, {"release":10},
        {"turn":{"clockwise":true}}
    ]"#,
    )?;
    assert_eq!(rows[7]["commands"], json!([]));
    assert_eq!(rows[8]["owner"], 11);
    assert_eq!(rows[9]["inputs"][0]["claim"], 11);
    assert_eq!(rows[9]["page"], 0);
    Ok(())
}
