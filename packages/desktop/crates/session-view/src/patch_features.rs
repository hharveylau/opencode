//! Fork-owned timeline additions: code-color toolbar control, math-block hover copy, footer agent
//! label, and solid-fill agent picker colors.

use std::hash::{DefaultHasher, Hash, Hasher};

use opencode_kit::model::{self, Message, Transcript};
use rune::{Color, El, Tx, col, el, icon, row, text};
use rune_theme_opencode::icons as ic;

use crate::TimelineHost;
use crate::focus::FocusExt;
use crate::palette::Pal;
use crate::style::{HOVER_FADE, INSTANT, UI_SMALL, hover_none};

/// Option C · Solid fill: every agent picker row, trigger, compact tile and checkmark is painted
/// by its position in the picker's agent list, cycling a fixed three-colour palette (cyan, amber,
/// violet) and wrapping back to cyan; no agent ID or name is matched. Fixed by the fork rather
/// than the theme.
#[derive(Clone, Copy, Debug)]
pub(crate) struct AgentPaint {
    pub fill: Color,
    pub ink: Color,
}

impl AgentPaint {
    /// The resting fill toned by the theme's pressed overlay while the picker is open, so the
    /// trigger keeps its agent color instead of turning the neutral grey pressed fill.
    pub(crate) fn open_fill(self, p: &Pal) -> Color {
        crate::palette::over(self.fill, p.pressed, p.pressed.a)
    }

    /// The menu's 18 pt agent swatch, rounded 5 pt.
    pub(crate) fn tile(self) -> El {
        el().key("agent-swatch").size(18.0, 18.0).radius(5.0).fill(self.fill)
    }
}

/// Dark and light fill / ink pairs in palette order: cyan, amber, violet.
const DARK: [(&str, &str); 3] = [
    ("#75D8CF", "#06211F"),
    ("#EFB85A", "#2A1904"),
    ("#BBA0F6", "#21143D"),
];
const LIGHT: [(&str, &str); 3] = [
    ("#0F7C75", "#FFFFFF"),
    ("#A96505", "#FFFFFF"),
    ("#6840B8", "#FFFFFF"),
];

/// The paint for an agent at `position` in the picker's agent list, wrapping every three agents.
pub(crate) fn agent_paint(p: &Pal, position: usize) -> AgentPaint {
    let (fill, ink) = if p.dark { DARK[position % DARK.len()] } else { LIGHT[position % LIGHT.len()] };
    let hex = |value: &str| rune::color::hex(value).unwrap_or(Color::TRANSPARENT);
    AgentPaint { fill: hex(fill), ink: hex(ink) }
}

pub(crate) fn color_button<S: TimelineHost>(p: &Pal, block: String) -> El {
    let scheme = opencode_ui::patch_features::active();
    let label = opencode_i18n::t!("rune.code.colors");
    let anchor = format!("code-colors:{block}");
    row()
        .key(anchor.clone())
        .role("button")
        .label(label)
        .help(label)
        .help_above()
        .h(24.0)
        .px(6.0)
        .center()
        .radius(6.0)
        .focus_default(p)
        .hover(p.hover)
        .press(p.pressed)
        .hover_motion(INSTANT, INSTANT)
        .child(text(scheme.label()).font(UI_SMALL).color(p.icon_muted))
        .on_press(move |s: &mut S, tx: &mut Tx| {
            s.open_code_colors(anchor.clone(), tx);
        })
}

pub(crate) fn math_block<S: TimelineHost>(
    p: &Pal,
    source: &str,
    ctx: &rune_kit::markdown::FenceContext<'_>,
    copied: &[String],
) -> Option<El> {
    let source = source.trim();
    let content = opencode_ui::patch_features::math_block(source, ctx, p.timeline_selection)?;
    let mut h = DefaultHasher::new();
    (ctx.index, source).hash(&mut h);
    let key = format!("math-copy-{:016x}", h.finish());
    let done = copied.contains(&key);
    let label = opencode_i18n::t!("ui.message.copy");
    let glyph = icon(if done { &ic::CHECK } else { &ic::OUTLINE_COPY }, 16.0).color(p.icon_muted);
    let copy = crate::copied::icon_button::<S>(p, "copy", key, done, label, true, glyph, source.to_owned());
    let backdrop = el()
        .key("math-actions-bg")
        .pin(Some(-24.0), Some(-3.0), Some(-3.0), Some(-8.0))
        .clip_fade_linear(24.0, 0.0, 0.0, 8.0)
        .inert()
        .child(el().w_full().h_full().radius(5.0).fill(p.bg_base));
    let actions = row()
        .key("math-actions")
        .gap(2.0)
        .pin(None, Some(4.0), Some(4.0), None)
        .child(backdrop)
        .child(copy);
    let idle = if hover_none() { 1.0 } else { 0.0 };
    Some(
        col()
            .w_full()
            .hover_group_focus()
            .hover_motion(HOVER_FADE, HOVER_FADE)
            .child(content)
            .child(actions.group_opacity(idle, 1.0)),
    )
}

pub(crate) fn footer_agent(t: &Transcript, ri: usize) -> Option<&str> {
    let from = t.prev_turn_boundary_before(ri).map_or(0, |i| i + 1);
    t.messages[from..=ri]
        .iter()
        .rev()
        .find_map(|m| match m {
            Message::Assistant(a) => a.agent.as_deref(),
            _ => None,
        })
        .filter(|a| !a.is_empty())
}

pub(crate) fn footer_item(agent: &str) -> String {
    model::capitalize(agent)
}

pub(crate) fn open_code_colors<S: TimelineHost>(s: &mut S, anchor: String, tx: &mut Tx) {
    let current = opencode_ui::patch_features::active();
    let menu = rune::PopupMenu::picker(
        opencode_ui::patch_features::CodeScheme::ALL
            .iter()
            .map(|s| (s.id(), s.label())),
        current.id(),
    );
    tx.popup_menu(menu, anchor, |s: &mut S, picked, tx| {
        if let Some(id) = picked {
            s.set_code_color_scheme(opencode_ui::patch_features::CodeScheme::parse(Some(id)), tx);
        }
    });
}
