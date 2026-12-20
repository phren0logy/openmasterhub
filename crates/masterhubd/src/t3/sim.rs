//! Offline JSON-lines simulator. No controller, HID, session discovery or desktop actions.
use super::board::{self, Action, Board, Feed};
use crate::mcp::ask::{self, Ask};
use anyhow::{Result, ensure};
use image::{Rgb, RgbImage, imageops};
use masterhub_core::{
    config::{Color, Config},
    ipc::TARGET_DIAL,
    render::{DIAL_SIZE, KEY_SIZE, Renderer},
};
use serde::Deserialize;
use serde_json::{Value, json};
use std::collections::VecDeque;
use std::{io::BufRead, path::Path};

#[derive(Deserialize)]
#[serde(rename_all = "snake_case", deny_unknown_fields)]
enum Event {
    Demo(usize),
    Snapshot(Value),
    Input(String, u8, String),
    Question { text: String, choices: Vec<String> },
    Offline,
    Sessions,
    Render(String),
}

pub(super) fn demo(count: usize) -> Value {
    let titles = [
        "Review API",
        "Fix fonts",
        "Run tests",
        "Sync docs",
        "Check CI",
        "Pick logo",
        "Retry build",
        "Format",
        "Release",
        "Design",
        "Choose DB",
        "Lint CSS",
    ];
    let statuses = ["waiting", "failed", "running", "completed", "idle"];
    let rows: Vec<_> = (0..count)
        .map(|i| {
            let title = titles.get(i).map_or_else(|| format!("Task {i}"), |t| t.to_string());
            let mut row = json!({"id":format!("task-{i}"),"title":title,
            "projectId":if i%3==0 {"app"} else {"hub"},"status":statuses[i%5],"providerInstanceId":"codex"});
            if i % 5 == 0 {
                row["pendingRuntimeRequest"] = json!({"id":i});
            }
            if i == 2 {
                row["pullRequests"] =
                    json!([{"repository":"example/hub","number":42,"snapshot":{"state":"open","checksState":"passing"}}]);
            }
            if i == 3 {
                row["lineage"] = json!({"parentThreadId":"task-2","relationshipToParent":"subagent"});
            }
            row
        })
        .collect();
    json!({"schemaVersion":2,"projects":[{"id":"app","title":"Desktop"},{"id":"hub","title":"Hub"}],"threads":rows})
}

fn render(board: &Board, config: &Config, renderer: &Renderer, question: Option<&Ask>) -> Result<RgbImage> {
    let mut canvas = RgbImage::from_pixel(652, 278, Rgb([15, 16, 19]));
    for target in (0..15).chain([TARGET_DIAL]) {
        let (x, y, size) = if target == TARGET_DIAL {
            (400, 8, DIAL_SIZE)
        } else {
            (8 + 76 * i64::from(target % 5), 16 + 76 * i64::from(target / 5), KEY_SIZE)
        };
        let jpeg = if let Some(ask) = question.filter(|_| target < 5 || target == TARGET_DIAL) {
            ask::render_target(ask, renderer, target, 0)?
        } else {
            board::render(renderer, config, board.display(target).unwrap(), size, 0)?
        };
        let frame = image::load_from_memory(&jpeg)?.to_rgb8();
        ensure!(frame.dimensions() == (size, size), "invalid display size");
        imageops::replace(&mut canvas, &frame, x, y);
    }
    let leds = &config.leds;
    let mut light = |x, y, w, h, c: Option<Color>| {
        let c = c.map(|color| color.0).unwrap_or_default();
        imageops::replace(&mut canvas, &RgbImage::from_pixel(w, h, Rgb([c.r, c.g, c.b])), x, y);
    };
    light(8, 256, 376, 8, leds.base);
    for i in 0..3 {
        light(408 + i * 24, 256, 18, 8, leds.knob.as_ref().and_then(|l| l.get(i as usize)));
    }
    for i in 0..5 {
        light(520 + i * 24, 256, 18, 8, leds.fader.as_ref().and_then(|l| l.get(i as usize)));
    }
    Ok(canvas)
}

pub(crate) fn run() -> Result<()> {
    let config = std::env::args().nth(2).map(|p| Config::load(Path::new(&p))).transpose()?.unwrap_or_default();
    let renderer = Renderer::new(config.font.as_deref());
    let mut board = Board::default();
    board.update(None, None);
    let mut queue = VecDeque::new();
    for line in std::io::stdin().lock().lines() {
        let mut action = Action::Refresh;
        let mut choice = None;
        match serde_json::from_str(&line?)? {
            Event::Demo(n) => {
                ensure!(n <= 10000, "too many sessions");
                board.update(Feed::parse(&demo(n), "sim", 0), None);
            }
            Event::Snapshot(data) => board.update(Feed::parse(&data, "sim", 0), None),
            Event::Sessions => {
                // Compare adapter output without registering a live source or opening a link.
                let snapshot = board.source().map(|(instance, sessions)| json!({
                    "instance": instance, "sessions": sessions,
                }));
                println!("{}", json!({"source": snapshot}));
                continue;
            }
            Event::Offline => board.update(None, None),
            Event::Question { text, choices } => {
                let mut ask = Ask::new(text, choices.into_iter().map(|c| (c, None)).collect(), config.font.clone())?;
                ask.ring = config.status.attention;
                queue.push_back(ask);
            }
            Event::Input(control, index, event)
                if !queue.is_empty() && (control == "dial" || (control == "key" && index < 5)) =>
            {
                if event == "down" {
                    if control == "key" {
                        choice = queue[0].choices.get(index as usize).map(|(text, _)| text.clone());
                    }
                    if control == "dial" || choice.is_some() {
                        queue.pop_front();
                    }
                }
            }
            Event::Input(control, index, event) => {
                action = board.input(&control, index, &event, None);
                if let Action::Open { id, .. } = &action {
                    board.acknowledge(id, None);
                }
            }
            Event::Render(path) => render(&board, &config, &renderer, queue.front())?.save(path)?,
        }
        println!(
            "{}",
            json!({"pending":queue.len(),"choice":choice,"action":format!("{action:?}"),"rows":(5..10).map(|i|board.binding(i)).collect::<Vec<_>>() })
        );
    }
    Ok(())
}
