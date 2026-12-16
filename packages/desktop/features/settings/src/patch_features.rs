//! Fork-owned persisted preferences.

use opencode_ui::patch_features::CodeScheme;
use serde_json::{Value, json};

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct State {
    pub code_colors: CodeScheme,
}

impl State {
    pub fn to_json(self) -> Value {
        json!({ "codeColors": self.code_colors.id() })
    }

    pub fn from_json(value: &Value) -> Self {
        Self {
            code_colors: CodeScheme::parse(value["codeColors"].as_str()),
        }
    }
}
