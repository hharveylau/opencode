//! Fork-owned display formatting adjustments.

/// Render UI USD amounts with the yuan sign while preserving the locale's placement and digits.
pub fn usd_text(text: String) -> String {
    if !text.contains('$') {
        return text;
    }
    text.replace("US$", "￥").replace('$', "￥")
}
