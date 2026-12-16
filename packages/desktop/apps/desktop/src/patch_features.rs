//! Fork-owned desktop integration for persisted code-color preferences.

use opencode_ui::patch_features::{CodeScheme, set_active};
use rune::Tx;

use crate::App;
use crate::settings::Settings;

pub(crate) fn set_code_colors(app: &mut App, scheme: CodeScheme, tx: &mut Tx) {
    tx.instant();
    set_active(scheme);
    app.change_settings(|settings| settings.patch_features.code_colors = scheme);
}

pub(crate) fn apply_palette(settings: &Settings) {
    set_active(settings.patch_features.code_colors);
}

pub(crate) fn sync_window(previous: &Settings, current: &Settings) {
    if previous.patch_features.code_colors != current.patch_features.code_colors {
        set_active(current.patch_features.code_colors);
    }
}
