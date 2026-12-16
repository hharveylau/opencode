//! Fork-owned Math-preview additions: hover copy button on rendered display math.

use std::hash::{DefaultHasher, Hash, Hasher};

use opencode_ui::palette::Pal;
use rune::{El, Tx, col, el, icon, row};
use rune_theme_opencode::icons as ic;

use crate::FilesHost;

pub(crate) fn math_block<H: FilesHost + 'static>(
    p: &Pal,
    source: &str,
    ctx: &rune_kit::markdown::FenceContext<'_>,
) -> Option<El> {
    let source = source.trim();
    let content = opencode_ui::patch_features::math_block(source, ctx, p.selection)?;
    let mut h = DefaultHasher::new();
    (ctx.index, source).hash(&mut h);
    let label = opencode_i18n::t!("ui.tool.execute.copyCode");
    let copy_text = source.to_owned();
    let copy = el()
        .key("math-copy")
        .role("button")
        .label_static(label)
        .help(label)
        .size(24.0, 24.0)
        .radius(4.0)
        .center()
        .fill(p.code_bg)
        .hover(p.hover)
        .child(icon(&ic::OUTLINE_COPY, 14.0).color(p.icon_muted))
        .on_press(move |_s: &mut H, tx: &mut Tx| {
            tx.copy(copy_text.clone());
        });
    let actions = row()
        .key(format!("math-actions-{:016x}", h.finish()))
        .gap(6.0)
        .center_y()
        .pin(None, Some(6.0), Some(8.0), None)
        .group_opacity(0.0, 1.0)
        .child(copy);
    Some(
        col()
            .w_full()
            .hover_group()
            .child(content)
            .child(actions),
    )
}
