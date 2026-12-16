//! Fork-owned timeline additions: code-color toolbar control and footer agent label.

use opencode_kit::model::{self, Message, Transcript};
use rune::{El, Tx, row, text};

use crate::TimelineHost;
use crate::focus::FocusExt;
use crate::palette::Pal;
use crate::style::{INSTANT, UI_SMALL};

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
