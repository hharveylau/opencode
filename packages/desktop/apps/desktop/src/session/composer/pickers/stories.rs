//! The storybook's Pickers story (Composer › Pickers): the open session's agent, model and
//! effort in the toolbar. Its variants open the model list or show a pick the next prompt will
//! switch the session to, Recent (the current model first) and Favorites leading it, a search
//! that mistypes Gemini, or one that finds nothing. M opens and closes the list, E cycles the
//! effort (⇧⌘D), A the agent (⌘.), F stars the lit model (⌘F), T types a typo, R replays.
//!
//! Composer › Agent colors shows the solid-fill agent triggers and menu for Plan, Build, Explain
//! and a custom agent, plus compact icon tiles and the narrow drawer.

use crate::pickers::PickerHost as _;
use rune::{El, Play, TextEdit, row};
use serde_json::json;

use crate::App;
use crate::palette::Pal;
use crate::pickers::Kind;
use crate::stories::{Story, Trigger, composer_view, frame, replay, stage};

pub const KEYS: &[Trigger] = &[
    replay(open),
    Trigger { key: 'm', label: "Open or close the model list", run: |s, _| s.open_picker(Kind::Model) },
    Trigger { key: 'e', label: "Next effort", run: |s, _| cycle(s, Kind::Effort) },
    Trigger { key: 'a', label: "Next agent", run: |s, _| cycle(s, Kind::Agent) },
    Trigger { key: 'f', label: "Star or unstar the lit model", run: |s, _| {
        if let Some(key) = s.picker_active() { s.toggle_favorite(&key, false); }
    } },
    Trigger { key: 't', label: "Search a typo (gemiin)", run: |s, _| search(s, "gemiin") },
];

pub const VARIANTS: &[(&str, usize)] = &[
    ("Model list", 0),
    ("Picked", 1),
    ("Recent and Favorites", 2),
    ("A typo in the search", 3),
    ("An empty search", 4),
];

/// The model list open on `query`, as if typed.
fn search(s: &mut App, query: &str) {
    if s.composer_ext.pickers.open().is_some() { s.close_picker(false); }
    s.open_picker(Kind::Model);
    s.composer_ext.pickers.search = TextEdit::new(query);
    s.composer_ext.pickers.search.focused = true;
}

fn open(s: &mut App, _: &mut Play<App>) {
    s.finish_stream();
    s.settings.show_agent = true;
    if s.fixture_run.variant == 1 {
        for (kind, key) in [(Kind::Agent, "plan"), (Kind::Model, "openai:gpt-5"), (Kind::Effort, "low")] {
            s.open_picker(kind);
            s.choose_picker(key);
        }
        s.composer.focused = false;
    } else if s.fixture_run.variant == 2 {
        s.composer_ext.pickers.prefs = Default::default();
        for key in ["google:gemini-2.5-pro", "openai:gpt-5", "anthropic:claude-opus-5-5"] {
            s.open_picker(Kind::Model);
            s.choose_picker(key);
        }
        s.composer_ext.pickers.prefs.toggle_favorite("openai:gpt-5");
        s.open_picker(Kind::Model);
    } else if s.fixture_run.variant == 3 {
        search(s, "gemiin");
    } else if s.fixture_run.variant == 4 {
        search(s, "zzzz");
    } else {
        s.open_picker(Kind::Model);
    }
}

fn cycle(s: &mut App, kind: Kind) {
    s.close_picker(false);
    let key = match kind { Kind::Agent => '.', _ => 'd' };
    let mods = rune::Mods { cmd: true, shift: kind == Kind::Effort, ..Default::default() };
    s.picker_key(&rune::KeyEvent { key: rune::Key::Command(key), mods }, &mut rune::Tx::default());
}

const AGENT_KEYS: &[Trigger] = &[replay(open_agent_colors)];

const AGENT_VARIANTS: &[(&str, usize)] = &[
    ("Plan menu", 0),
    ("Build menu", 1),
    ("Explain menu", 2),
    ("Custom agent", 3),
    ("Compact tiles", 4),
    ("Narrow drawer", 5),
];

/// The fixture's selectable agents, with Explain and a custom primary agent beside the built-ins.
fn agent_colors(s: &mut App) {
    s.finish_stream();
    s.settings.show_agent = true;
    s.composer_ext.pickers.load_agents(&json!([
        { "id": "plan", "name": "plan", "mode": "primary" },
        { "id": "build", "name": "build", "mode": "primary" },
        { "id": "explain", "name": "explain", "mode": "primary" },
        { "id": "custom", "name": "custom", "mode": "primary" },
    ]));
}

fn open_agent_colors(s: &mut App, _: &mut Play<App>) {
    agent_colors(s);
    let key = match *s.fixture_run.variant {
        1 => "build",
        2 => "explain",
        3 => "custom",
        4 => "build",
        5 => "explain",
        _ => "plan",
    };
    s.open_picker(Kind::Agent);
    s.choose_picker(key);
    s.composer.focused = false;
    if *s.fixture_run.variant != 4 {
        s.open_picker(Kind::Agent);
    }
}

fn compact_stage(s: &App, p: &Pal) -> El {
    let tiles = ["plan", "build", "explain", "custom"].into_iter().fold(
        row().key("agent-color-tiles").gap(12.0).center_y(),
        |row, agent| row.child(session_view::pickers::view::agent_icon(s, p, agent)),
    );
    frame(p, "story-composer").pt(16.0).pb(16.0).center().child(tiles)
}

fn agent_colors_view(s: &App, p: &Pal) -> El {
    match *s.fixture_run.variant {
        4 => compact_stage(s, p),
        5 => {
            session_view::style::set_narrow(true);
            composer_view(s, p)
        }
        _ => composer_view(s, p),
    }
}

rune_register::register!(crate::stories::STORY_LIST: crate::stories::Story = [
    crate::stories::Story::composer("Composer/Pickers", KEYS).variants(VARIANTS),
    Story { path: "Composer/Agent colors", scene: |s| stage(s, agent_colors_view), knobs: &[], keys: AGENT_KEYS, variants: AGENT_VARIANTS },
]);
