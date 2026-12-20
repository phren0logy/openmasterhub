//! Bake real board transitions and display frames into a portable, offline file.
use super::*;
use crate::mcp::ask::{self, Ask};
use base64::{Engine as _, engine::general_purpose::STANDARD};
use masterhub_core::{
    config::{Color, Config, Face},
    render::{DIAL_SIZE, KEY_SIZE, Renderer},
};
use serde_json::json;
use std::collections::VecDeque;

#[derive(Default)]
struct Atlas {
    cache: BTreeMap<String, usize>,
    frames: Vec<Value>,
}

impl Atlas {
    fn add(&mut self, label: String, jpeg: Vec<u8>) -> usize {
        self.frames.push(json!([label, STANDARD.encode(jpeg)]));
        self.frames.len() - 1
    }

    fn frame(&mut self, renderer: &Renderer, config: &Config, data: &LiveData, size: u32) -> usize {
        let key = format!("{size}{data:?}");
        if let Some(id) = self.cache.get(&key) {
            return *id;
        }
        let label = match data {
            LiveData::Tile { title, detail, .. } => format!("{title} {detail}"),
            LiveData::Card { name, sub, .. } => format!("{name} · {sub}"),
            LiveData::Radar { project, .. } => format!("Radar · {project}"),
            _ => unreachable!(),
        };
        let id = self.add(label, render(renderer, config, data, size, 0).unwrap());
        self.cache.insert(key, id);
        id
    }
}

// The feed is fixed. Navigation, unread flags and Away are the only persistent
// state here. Timed deep links are deliberately never dispatched.
fn intern(
    board: Board,
    states: &mut BTreeMap<String, usize>,
    queue: &mut VecDeque<Board>,
) -> usize {
    let unread: Vec<_> = board
        .history
        .observations
        .values()
        .map(|(_, flag, _)| flag)
        .collect();
    let key = format!(
        "{:?}",
        (
            board.mode,
            board.pinned,
            &board.selected,
            &board.project,
            &board.path,
            board.history.away,
            unread
        )
    );
    let index = states.len();
    *states.entry(key).or_insert_with(|| {
        assert!(index < 4096);
        queue.push_back(board);
        index
    })
}

fn example() -> Board {
    let mut demo = crate::t3::sim::demo(6);
    demo["threads"][5]["pendingRuntimeRequest"] = Value::Null;
    demo["threads"][5]["status"] = json!("running");
    demo["threads"][2]["pullRequests"][0]["host"] = json!("github.com");
    demo["threads"][2]["pullRequests"][0]["snapshot"]["checksState"] = json!("failing");
    let mut board = Board::default();
    board.update(Feed::parse(&demo, "sim", 0), None);
    assert!(board.feed.entries.iter().any(|e| e.pr));
    board
}

#[test]
#[ignore = "writes a self-contained HTML preview"]
fn export_board() {
    let config = std::env::var_os("OMH_PREVIEW_CONFIG")
        .map(|path| Config::load(Path::new(&path)).unwrap())
        .unwrap_or_default();
    let mut data = bake(&config, None);
    for (name, base, working, ready, attention, background) in [
        (
            "Glacier", "#a9a2ff", "#57cdff", "#42e5b7", "#ff708d", "#142e42",
        ),
        (
            "Ember", "#ffac64", "#f4c98e", "#b6da79", "#ff6047", "#39241d",
        ),
    ] {
        let mut variant = config.clone();
        variant.leds.base = Color::parse(base);
        variant.status.working = Color::parse(working).unwrap();
        variant.status.ready = Color::parse(ready).unwrap();
        variant.status.attention = Color::parse(attention).unwrap();
        let alt = bake(&variant, Color::parse(background));
        for field in ["states", "desktop", "question", "inbox"] {
            assert_eq!(data[field], alt[field]);
        }
        let frames = alt["frames"].as_array().unwrap();
        assert_eq!(frames.len(), data["frames"].as_array().unwrap().len());
        data["themes"][name] = Value::Array(
            frames
                .iter()
                .enumerate()
                .map(|(i, frame)| {
                    assert_eq!(frame[0], data["frames"][i][0]);
                    frame[1].clone()
                })
                .collect(),
        );
    }
    write_preview(data);
}

fn bake(config: &Config, background: Option<Color>) -> Value {
    let renderer = Renderer::new(config.font.as_deref());
    let mut atlas = Atlas::default();
    let mut states = BTreeMap::new();
    let mut queue = VecDeque::new();
    let mut graph = Vec::new();
    intern(example(), &mut states, &mut queue);
    while let Some(board) = queue.pop_front() {
        let images: Vec<_> = (0..15)
            .chain([TARGET_DIAL])
            .map(|k| {
                let size = if k == TARGET_DIAL {
                    DIAL_SIZE
                } else {
                    KEY_SIZE
                };
                atlas.frame(&renderer, config, board.display(k).unwrap(), size)
            })
            .collect();
        let mut edges = Vec::new();
        for k in 0..20 {
            let mut next = board.clone();
            let (kind, index, event) = match k {
                15 => ("dial", 0, "down"),
                16 => ("dial", 0, "ccw"),
                17 => ("dial", 0, "cw"),
                18 => ("roller", 0, "toward"),
                19 => ("roller", 0, "away"),
                _ => ("key", k, "down"),
            };
            let action = next.input(kind, index, event, None);
            let message = match action {
                Action::Open { id, .. } => {
                    let title = &board
                        .feed
                        .entries
                        .iter()
                        .find(|e| e.id == id)
                        .unwrap()
                        .title;
                    next.acknowledge(&id, None);
                    format!("Would open {title}")
                }
                Action::Ignore => "Empty slot".into(),
                _ => String::new(),
            };
            let id = intern(next, &mut states, &mut queue);
            edges.push(if message.is_empty() {
                json!(id)
            } else {
                json!([id, message])
            });
        }
        graph.push(json!([images, edges, format!("{:?}", board.mode)]));
    }
    let labels = [
        "Play",
        "Prev",
        "Next",
        "Vol −",
        "Vol +",
        "Mute",
        "Term",
        "Browser",
        "Screenshot",
        "12:30",
        "Session",
        "Sessions",
        "Profiles",
        "More",
        "Threads",
    ];
    let page = config
        .profiles
        .iter()
        .find(|p| p.name == "Desktop")
        .and_then(|p| p.pages.first());
    let mut desktop = Vec::new();
    for (i, fallback) in labels.iter().enumerate() {
        let face = page.and_then(|p| p.key(i as u8)).map(|k| &k.face);
        let label = face
            .and_then(|f| f.label.clone())
            .unwrap_or_else(|| fallback.to_string());
        // Copy only visible text and colours, never paths, bindings or commands.
        let mut display = Face {
            label: Some(label.clone()),
            background: face
                .and_then(|f| f.background)
                .or_else(|| Color::parse("#232b3b")),
            text_color: face
                .and_then(|f| f.text_color)
                .or_else(|| Color::parse("#b3c9ff")),
            ..Default::default()
        };
        if background.is_some() {
            display.background = background;
            display.text_color = Some(config.status.working);
        }
        desktop.push(atlas.add(
            label,
            renderer.render(&display, KEY_SIZE, None, None, 0).unwrap(),
        ));
    }
    desktop.push(atlas.frame(
        &renderer,
        config,
        &LiveData::Card {
            caption: "Now playing".into(),
            name: "Night drive".into(),
            sub: "Sample track".into(),
            ring: GREEN,
        },
        DIAL_SIZE,
    ));
    let choices = ["Run tests", "Review", "Skip"];
    let ask = Ask::new(
        "What should I do before merging?".into(),
        choices.iter().map(|s| (s.to_string(), None)).collect(),
        config.font.clone(),
    )
    .unwrap();
    let mut render_card = |mut card: Ask| -> Vec<usize> {
        card.ring = config.status.attention;
        (0..5)
            .chain([TARGET_DIAL])
            .map(|i| {
                let label = if i == TARGET_DIAL {
                    card.question.as_str()
                } else {
                    card.choices
                        .get(i as usize)
                        .map_or("", |choice| choice.0.as_str())
                };
                atlas.add(
                    label.into(),
                    ask::render_target(&card, &renderer, i, 0).unwrap(),
                )
            })
            .collect()
    };
    let question = render_card(ask);
    let inbox: Vec<_> = crate::t3::inbox::preview_cards()
        .into_iter()
        .map(render_card)
        .collect();
    json!({"states":graph,"frames":atlas.frames,"desktop":desktop,"question":question,"inbox":inbox})
}

fn write_preview(data: Value) {
    let html = include_str!("../../../../../tools/board-preview/board.html").replace(
        "/*BOARD_DATA*/ null",
        &data.to_string().replace('<', "\\u003c"),
    );
    assert!(!html.contains("/*BOARD_DATA*/"));
    let out = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../target/board-preview.html");
    std::fs::create_dir_all(out.parent().unwrap()).unwrap();
    std::fs::write(out, html).unwrap();
    println!(
        "{} states, {} unique frames",
        data["states"].as_array().unwrap().len(),
        data["frames"].as_array().unwrap().len()
    );
}
