//! SVG rasterization with text: Rune's image cache decodes SVGs without fonts, so `<text>` and
//! `<tspan>` elements disappear. Text-bearing SVGs are rasterized through `SvgRasterOptions` with
//! app-supplied face bytes instead, then handed to the image cache as straight-alpha RGBA8.

use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::Arc;

use rune::{Image, ImageCache, SvgRasterOptions};

const FALLBACK_FAMILY: &str = "Noto Sans SC";
const SANS_FONTS: &[&str] = &[
    "NotoSansSC-VF.ttf",
    "NotoSansSC-Regular.ttf",
    "NotoSansSC-Regular.otf",
];
const UI_SANS_FONTS: &[&str] = &["segoeui.ttf", "seguisb.ttf", "segoeuib.ttf"];
const MONO_FONTS: &[&str] = &["UbuntuSansMono-Regular.ttf", "UbuntuSansMono[wght].ttf"];
const MONO_BOLD_FONTS: &[&str] = &["UbuntuSansMono-Bold.ttf"];

/// Rasterizes an SVG through Rune's font-aware path when it contains text elements and the
/// configured faces are available. Returns `None` for vector-only SVGs, missing fonts, or
/// rasterization failures so the caller can use the ordinary `ImageCache` decode.
pub(super) fn decode_text_svg(cache: &ImageCache, bytes: &Arc<[u8]>, dark: bool) -> Option<Image> {
    if !has_text_elements(bytes) {
        return None;
    }
    let fonts = load_fonts();
    if fonts.is_empty() {
        return None;
    }
    let mut options = SvgRasterOptions::new(0).fallback_family(FALLBACK_FAMILY);
    for font in fonts {
        options = options.font_bytes(font);
    }
    let prepared = prepare_svg(bytes, dark);
    let source = prepared.as_deref().unwrap_or(bytes);
    let (width, height, rgba) = rune::svg_rgba_with_options(source, &options).ok()?;
    Some(cache.rgba(width, height, rgba))
}

/// Resolves `prefers-color-scheme` media queries and CSS custom properties, then maps generic UI
/// font families to the loaded faces before rasterization. Rune's CSS parser drops `@media` and
/// `var(...)` values and treats `system-ui` as the fallback family, so an SVG authored with a
/// dark/light palette and system font stack otherwise loses its colors and weight hierarchy.
fn prepare_svg(bytes: &[u8], dark: bool) -> Option<Vec<u8>> {
    let source = std::str::from_utf8(bytes).ok()?;
    let content_ranges = style_content_ranges(source);
    let attr_ranges = attribute_value_ranges(source, &content_ranges);
    let mut styles: Vec<String> = content_ranges
        .iter()
        .map(|&(start, end)| flatten_color_scheme_media(&source[start..end], dark))
        .collect();
    let mut vars = HashMap::new();
    for style in &styles {
        collect_custom_properties(style, &mut vars);
    }
    for &(start, end, is_style) in &attr_ranges {
        if !is_style {
            continue;
        }
        collect_declarations(&source[start..end], |prop, value| {
            let prop = prop.trim();
            if prop.starts_with("--") {
                vars.insert(prop.to_owned(), value.trim().to_owned());
            }
        });
    }
    for style in &mut styles {
        *style = rewrite_css_vars(style, &vars, 0);
    }
    let mut replacements: Vec<(usize, usize, String)> = content_ranges
        .iter()
        .zip(styles)
        .map(|(&(start, end), style)| (start, end, style))
        .collect();
    for &(start, end, _) in &attr_ranges {
        let rewritten = rewrite_css_vars(&source[start..end], &vars, 0);
        if rewritten.as_str() != &source[start..end] {
            replacements.push((start, end, rewritten));
        }
    }
    replacements.sort_unstable_by_key(|&(start, _, _)| start);
    let mut out = String::with_capacity(source.len());
    let mut copied = 0usize;
    for (start, end, replacement) in replacements {
        if replacement.as_str() == &source[start..end] {
            continue;
        }
        out.push_str(&source[copied..start]);
        out.push_str(&replacement);
        copied = end;
    }
    out.push_str(&source[copied..]);
    let mapped = map_font_families(out.as_bytes());
    Some(mapped.unwrap_or_else(|| out.into_bytes()))
}

/// Rewrites top-level `@media` blocks for the active appearance: matching
/// `prefers-color-scheme` bodies are unwrapped in place (preserving CSS cascade order) and
/// non-matching ones are dropped. Other `@media` rules stay untouched for Rune's parser to skip.
fn flatten_color_scheme_media(css: &str, dark: bool) -> String {
    let bytes = css.as_bytes();
    let mut out = String::with_capacity(css.len());
    let mut copied = 0usize;
    let mut i = 0usize;
    while i < bytes.len() {
        match bytes[i] {
            b'"' | b'\'' => i = skip_quoted(bytes, i),
            b'/' if bytes.get(i + 1) == Some(&b'*') => i = skip_comment(bytes, i),
            b'@' if i + 6 <= bytes.len()
                && bytes[i + 1..i + 6].eq_ignore_ascii_case(b"media")
                && !(i + 6 < bytes.len() && is_ident(bytes[i + 6])) =>
            {
                let mut prelude_start = i + 6;
                while prelude_start < bytes.len() && bytes[prelude_start].is_ascii_whitespace() {
                    prelude_start += 1;
                }
                let mut brace = prelude_start;
                while brace < bytes.len() && bytes[brace] != b'{' && bytes[brace] != b';' {
                    match bytes[brace] {
                        b'"' | b'\'' => brace = skip_quoted(bytes, brace),
                        b'/' if bytes.get(brace + 1) == Some(&b'*') => brace = skip_comment(bytes, brace),
                        _ => brace += 1,
                    }
                }
                if brace < bytes.len() && bytes[brace] == b'{' {
                    let body_end = matching_brace_end(bytes, brace).unwrap_or(bytes.len());
                    if let Some(wants_dark) = prefers_color_scheme(&css[prelude_start..brace]) {
                        out.push_str(&css[copied..i]);
                        if wants_dark == dark {
                            let body = &css[brace + 1..body_end.min(css.len())];
                            out.push_str(&flatten_color_scheme_media(body, dark));
                        }
                        copied = (body_end + 1).min(css.len());
                        i = copied;
                        continue;
                    }
                    i = (body_end + 1).min(bytes.len());
                    continue;
                }
                i += 6;
            }
            _ => i += 1,
        }
    }
    out.push_str(&css[copied..]);
    out
}

fn prefers_color_scheme(prelude: &str) -> Option<bool> {
    const FEATURE: &str = "prefers-color-scheme";
    let lower = prelude.to_ascii_lowercase();
    let at = lower.find(FEATURE)?;
    let mut rest = lower[at + FEATURE.len()..].trim_start();
    rest = rest.strip_prefix(':')?.trim_start();
    let value: String = rest
        .chars()
        .take_while(|c| c.is_ascii_alphabetic() || *c == '-')
        .collect();
    let dark = match value.as_str() {
        "dark" => true,
        "light" => false,
        _ => return None,
    };
    let negated = lower[..at]
        .split(|c: char| !(c.is_ascii_alphanumeric() || c == '-'))
        .any(|word| word == "not");
    Some(if negated { !dark } else { dark })
}

fn style_content_ranges(source: &str) -> Vec<(usize, usize)> {
    let bytes = source.as_bytes();
    let mut ranges = Vec::new();
    let mut search = 0usize;
    while let Some(found) = find_ascii_ci(bytes, b"<style", search) {
        let mut at = found + 6;
        if !matches!(bytes.get(at), Some(b' ' | b'\t' | b'\r' | b'\n' | b'>' | b'/')) {
            search = at;
            continue;
        }
        let Some(tag_end) = find_byte(bytes, b'>', at) else { break };
        let close = find_ascii_ci(bytes, b"</style", tag_end + 1).unwrap_or(bytes.len());
        ranges.push((tag_end + 1, close));
        search = find_byte(bytes, b'>', close).map_or(bytes.len(), |i| i + 1);
    }
    ranges
}

/// Value ranges for every attribute outside `<style>` content, flagged when the attribute is
/// `style`. Presentation attributes can carry `var(...)` too (`<path fill="var(--s-muted)">`);
/// Rune rejects them as paint values and falls back to black, so they are resolved alongside CSS.
fn attribute_value_ranges(source: &str, style_ranges: &[(usize, usize)]) -> Vec<(usize, usize, bool)> {
    let bytes = source.as_bytes();
    let mut ranges = Vec::new();
    let mut i = 0usize;
    while i < bytes.len() {
        if let Some(&(_, end)) = style_ranges.iter().find(|&&(start, end)| i >= start && i < end) {
            i = end;
            continue;
        }
        if bytes[i] != b'<' {
            i += 1;
            continue;
        }
        if bytes[i..].starts_with(b"<!--") {
            i = find_ascii_ci(bytes, b"-->", i + 4).map_or(bytes.len(), |end| end + 3);
            continue;
        }
        if bytes[i..].starts_with(b"<![CDATA[") {
            i = find_ascii_ci(bytes, b"]]>", i + 9).map_or(bytes.len(), |end| end + 3);
            continue;
        }
        if bytes.get(i + 1) == Some(&b'?') {
            i = find_ascii_ci(bytes, b"?>", i + 2).map_or(bytes.len(), |end| end + 2);
            continue;
        }
        if bytes.get(i + 1) == Some(&b'!') {
            i = find_byte(bytes, b'>', i + 2).map_or(bytes.len(), |end| end + 1);
            continue;
        }
        let mut j = i + 1;
        while j < bytes.len() && !bytes[j].is_ascii_whitespace() && !matches!(bytes[j], b'>' | b'/' | b'=') {
            j += 1;
        }
        let mut tag_closed = false;
        while j < bytes.len() {
            while j < bytes.len() && bytes[j].is_ascii_whitespace() {
                j += 1;
            }
            if j >= bytes.len() {
                break;
            }
            if bytes[j] == b'>' {
                j += 1;
                tag_closed = true;
                break;
            }
            if bytes[j] == b'/' {
                j += 1;
                continue;
            }
            let name_start = j;
            while j < bytes.len()
                && !bytes[j].is_ascii_whitespace()
                && !matches!(bytes[j], b'=' | b'>' | b'/' | b'"' | b'\'')
            {
                j += 1;
            }
            if j == name_start {
                j += 1;
                continue;
            }
            let name_end = j;
            while j < bytes.len() && bytes[j].is_ascii_whitespace() {
                j += 1;
            }
            if bytes.get(j) != Some(&b'=') {
                continue;
            }
            j += 1;
            while j < bytes.len() && bytes[j].is_ascii_whitespace() {
                j += 1;
            }
            let Some(&first) = bytes.get(j) else { break };
            if first == b'"' || first == b'\'' {
                let start = j + 1;
                let mut end = start;
                while end < bytes.len() && bytes[end] != first {
                    end += 1;
                }
                if end >= bytes.len() {
                    j = bytes.len();
                    break;
                }
                let is_style = bytes[name_start..name_end].eq_ignore_ascii_case(b"style");
                ranges.push((start, end, is_style));
                j = end + 1;
            } else {
                let start = j;
                while j < bytes.len() && !bytes[j].is_ascii_whitespace() && !matches!(bytes[j], b'>' | b'/') {
                    j += 1;
                }
                if j > start {
                    let is_style = bytes[name_start..name_end].eq_ignore_ascii_case(b"style");
                    ranges.push((start, j, is_style));
                }
            }
        }
        i = if tag_closed { j } else { bytes.len() };
    }
    ranges
}

fn collect_custom_properties(css: &str, out: &mut HashMap<String, String>) {
    let bytes = css.as_bytes();
    let mut i = 0usize;
    while i < bytes.len() {
        i = skip_css_space_and_comments(bytes, i);
        if i >= bytes.len() {
            break;
        }
        if bytes[i] == b'@' {
            i = skip_css_at_rule(bytes, i);
            continue;
        }
        while i < bytes.len() && !matches!(bytes[i], b'{' | b'}') {
            match bytes[i] {
                b'"' | b'\'' => i = skip_quoted(bytes, i),
                b'/' if bytes.get(i + 1) == Some(&b'*') => i = skip_comment(bytes, i),
                _ => i += 1,
            }
        }
        if i >= bytes.len() {
            break;
        }
        if bytes[i] == b'}' {
            i += 1;
            continue;
        }
        let body_start = i + 1;
        let body_end = matching_brace_end(bytes, i).unwrap_or(bytes.len());
        collect_declarations(&css[body_start..body_end], |prop, value| {
            let prop = prop.trim();
            if prop.starts_with("--") {
                out.insert(prop.to_owned(), value.trim().to_owned());
            }
        });
        i = (body_end + 1).min(bytes.len());
    }
}

fn collect_declarations(body: &str, mut f: impl FnMut(&str, &str)) {
    let bytes = body.as_bytes();
    let mut start = 0usize;
    let mut paren = 0usize;
    let mut i = 0usize;
    while i < bytes.len() {
        match bytes[i] {
            b'"' | b'\'' => i = skip_quoted(bytes, i),
            b'/' if bytes.get(i + 1) == Some(&b'*') => i = skip_comment(bytes, i),
            b'(' => {
                paren += 1;
                i += 1;
            }
            b')' => {
                paren = paren.saturating_sub(1);
                i += 1;
            }
            b';' if paren == 0 => {
                visit_declaration(&body[start..i], &mut f);
                start = i + 1;
                i += 1;
            }
            _ => i += 1,
        }
    }
    visit_declaration(&body[start..], &mut f);
}

fn visit_declaration(item: &str, f: &mut impl FnMut(&str, &str)) {
    let item = item.trim();
    if item.is_empty() {
        return;
    }
    let Some((prop, value)) = item.split_once(':') else { return };
    let prop = prop.trim();
    if prop.is_empty() || value.trim().is_empty() {
        return;
    }
    f(prop, value);
}

fn rewrite_css_vars(input: &str, vars: &HashMap<String, String>, depth: usize) -> String {
    if depth > 16 || !contains_ascii_ci(input.as_bytes(), b"var(") {
        return input.to_owned();
    }
    let bytes = input.as_bytes();
    let mut out = String::with_capacity(input.len());
    let mut copied = 0usize;
    let mut i = 0usize;
    while i < bytes.len() {
        match bytes[i] {
            b'"' | b'\'' => i = skip_quoted(bytes, i),
            b'/' if bytes.get(i + 1) == Some(&b'*') => i = skip_comment(bytes, i),
            b'v' | b'V'
                if i + 4 <= bytes.len()
                    && bytes[i..i + 4].eq_ignore_ascii_case(b"var(")
                    && !(i > 0 && is_ident(bytes[i - 1])) =>
            {
                let Some(close) = matching_paren_end(bytes, i + 3) else {
                    i += 4;
                    continue;
                };
                let inner = &input[i + 4..close];
                if let Some(resolved) = resolve_var(inner, vars, depth) {
                    out.push_str(&input[copied..i]);
                    out.push_str(&resolved);
                    copied = close + 1;
                }
                i = close + 1;
            }
            _ => i += 1,
        }
    }
    if copied == 0 {
        return input.to_owned();
    }
    out.push_str(&input[copied..]);
    out
}

fn resolve_var(inner: &str, vars: &HashMap<String, String>, depth: usize) -> Option<String> {
    let (name, fallback) = split_first_top_comma(inner);
    let name = name.trim();
    if !name.starts_with("--") {
        return None;
    }
    if let Some(value) = vars.get(name) {
        return Some(rewrite_css_vars(value.trim(), vars, depth + 1));
    }
    let fallback = fallback?;
    Some(rewrite_css_vars(fallback.trim(), vars, depth + 1))
}

fn split_first_top_comma(input: &str) -> (&str, Option<&str>) {
    let bytes = input.as_bytes();
    let mut paren = 0usize;
    let mut i = 0usize;
    while i < bytes.len() {
        match bytes[i] {
            b'"' | b'\'' => i = skip_quoted(bytes, i),
            b'(' => {
                paren += 1;
                i += 1;
            }
            b')' => {
                paren = paren.saturating_sub(1);
                i += 1;
            }
            b',' if paren == 0 => return (&input[..i], Some(&input[i + 1..])),
            _ => i += 1,
        }
    }
    (input, None)
}

fn skip_css_space_and_comments(bytes: &[u8], mut i: usize) -> usize {
    loop {
        while i < bytes.len() && bytes[i].is_ascii_whitespace() {
            i += 1;
        }
        if bytes.get(i) == Some(&b'/') && bytes.get(i + 1) == Some(&b'*') {
            i = skip_comment(bytes, i);
            continue;
        }
        return i;
    }
}

fn skip_css_at_rule(bytes: &[u8], start: usize) -> usize {
    let mut i = start + 1;
    let mut depth = 0usize;
    while i < bytes.len() {
        match bytes[i] {
            b'"' | b'\'' => i = skip_quoted(bytes, i),
            b'/' if bytes.get(i + 1) == Some(&b'*') => i = skip_comment(bytes, i),
            b'{' => {
                depth += 1;
                i += 1;
            }
            b'}' => {
                depth = depth.saturating_sub(1);
                i += 1;
                if depth == 0 {
                    break;
                }
            }
            b';' if depth == 0 => {
                i += 1;
                break;
            }
            _ => i += 1,
        }
    }
    i
}

fn matching_brace_end(bytes: &[u8], open: usize) -> Option<usize> {
    let mut depth = 0usize;
    let mut i = open;
    while i < bytes.len() {
        match bytes[i] {
            b'"' | b'\'' => i = skip_quoted(bytes, i),
            b'/' if bytes.get(i + 1) == Some(&b'*') => i = skip_comment(bytes, i),
            b'{' => {
                depth += 1;
                i += 1;
            }
            b'}' => {
                depth = depth.saturating_sub(1);
                if depth == 0 {
                    return Some(i);
                }
                i += 1;
            }
            _ => i += 1,
        }
    }
    None
}

fn matching_paren_end(bytes: &[u8], open: usize) -> Option<usize> {
    let mut depth = 0usize;
    let mut i = open;
    while i < bytes.len() {
        match bytes[i] {
            b'"' | b'\'' => i = skip_quoted(bytes, i),
            b'(' => {
                depth += 1;
                i += 1;
            }
            b')' => {
                depth = depth.saturating_sub(1);
                if depth == 0 {
                    return Some(i);
                }
                i += 1;
            }
            _ => i += 1,
        }
    }
    None
}

fn skip_quoted(bytes: &[u8], start: usize) -> usize {
    let quote = bytes[start];
    let mut i = start + 1;
    while i < bytes.len() {
        if bytes[i] == b'\\' {
            i = (i + 2).min(bytes.len());
            continue;
        }
        i += 1;
        if bytes[i - 1] == quote {
            break;
        }
    }
    i
}

fn skip_comment(bytes: &[u8], start: usize) -> usize {
    let mut i = start + 2;
    while i + 1 < bytes.len() {
        if bytes[i] == b'*' && bytes[i + 1] == b'/' {
            return i + 2;
        }
        i += 1;
    }
    bytes.len()
}

fn find_byte(bytes: &[u8], needle: u8, from: usize) -> Option<usize> {
    bytes.get(from..)?.iter().position(|&b| b == needle).map(|i| from + i)
}

fn find_ascii_ci(bytes: &[u8], needle: &[u8], from: usize) -> Option<usize> {
    if needle.is_empty() {
        return (from <= bytes.len()).then_some(from);
    }
    let end = bytes.len().checked_sub(needle.len())? + 1;
    if from >= end {
        return None;
    }
    (from..end).find(|&i| bytes[i..i + needle.len()].eq_ignore_ascii_case(needle))
}

fn contains_ascii_ci(bytes: &[u8], needle: &[u8]) -> bool {
    find_ascii_ci(bytes, needle, 0).is_some()
}

/// Rune has a single fallback family, so generic `monospace` would resolve to Noto Sans SC, and
/// `system-ui` resolves to that fallback before reaching the explicit `"Segoe UI"` entry. Rewrite
/// only font-family declarations/attributes to name the loaded multi-weight faces.
fn map_font_families(bytes: &[u8]) -> Option<Vec<u8>> {
    const NEEDLE: &[u8] = b"font-family";
    let mut out = Vec::new();
    let mut copied = 0usize;
    let mut search = 0usize;
    while search + NEEDLE.len() <= bytes.len() {
        if !bytes[search..search + NEEDLE.len()].eq_ignore_ascii_case(NEEDLE) {
            search += 1;
            continue;
        }
        let mut at = search + NEEDLE.len();
        while at < bytes.len() && bytes[at].is_ascii_whitespace() {
            at += 1;
        }
        if !matches!(bytes.get(at), Some(b':' | b'=')) {
            search += NEEDLE.len();
            continue;
        }
        at += 1;
        while at < bytes.len() && bytes[at].is_ascii_whitespace() {
            at += 1;
        }
        let quote = match bytes.get(at) {
            Some(&q @ (b'"' | b'\'')) => {
                at += 1;
                Some(q)
            }
            _ => None,
        };
        let value_start = at;
        let mut value_end = at;
        while value_end < bytes.len() {
            let byte = bytes[value_end];
            if quote == Some(byte) || (quote.is_none() && matches!(byte, b';' | b'}' | b'<')) {
                break;
            }
            value_end += 1;
        }
        for (start, end, replacement) in mapped_family_spans(&bytes[value_start..value_end]) {
            let (start, end) = (value_start + start, value_start + end);
            out.extend_from_slice(&bytes[copied..start]);
            out.extend_from_slice(replacement);
            copied = end;
        }
        search = value_end.max(search + NEEDLE.len());
    }
    if copied == 0 {
        return None;
    }
    out.extend_from_slice(&bytes[copied..]);
    Some(out)
}

/// Byte ranges and replacements for standalone generic family tokens in a font-family value.
fn mapped_family_spans(value: &[u8]) -> Vec<(usize, usize, &'static [u8])> {
    const TOKENS: [(&[u8], &[u8]); 4] = [
        (b"monospace", b"Ubuntu Sans Mono"),
        (b"ui-monospace", b"Ubuntu Sans Mono"),
        (b"system-ui", b"Segoe UI"),
        (b"ui-sans-serif", b"Segoe UI"),
    ];
    let mut spans: Vec<(usize, usize, &'static [u8])> = Vec::new();
    for (token, replacement) in TOKENS {
        let mut start = 0;
        while start + token.len() <= value.len() {
            let Some(found) = value[start..].windows(token.len()).position(|w| w.eq_ignore_ascii_case(token)) else { break };
            let begin = start + found;
            let end = begin + token.len();
            let left = begin > 0 && is_ident(value[begin - 1]);
            let right = end < value.len() && is_ident(value[end]);
            if !left && !right && !spans.iter().any(|&(a, b, _)| begin < b && end > a) {
                spans.push((begin, end, replacement));
            }
            start = end;
        }
    }
    spans.sort_unstable_by_key(|&(start, _, _)| start);
    spans
}

fn is_ident(byte: u8) -> bool {
    byte.is_ascii_alphanumeric() || matches!(byte, b'-' | b'_')
}

fn has_text_elements(bytes: &[u8]) -> bool {
    const TAGS: [&[u8]; 4] = [b"<text", b"<tspan", b"<tref", b"<foreignobject"];
    TAGS.iter()
        .any(|tag| bytes.windows(tag.len()).any(|window| window.eq_ignore_ascii_case(tag)))
}

fn load_fonts() -> Vec<Arc<[u8]>> {
    let dirs = font_dirs();
    let mut fonts = Vec::new();
    if let Some(font) = read_first(&dirs, SANS_FONTS) {
        fonts.push(font);
    }
    for name in UI_SANS_FONTS {
        if let Some(font) = read_named(&dirs, name) {
            fonts.push(font);
        }
    }
    if let Some(font) = read_first(&dirs, MONO_FONTS) {
        fonts.push(font);
        if let Some(bold) = read_first(&dirs, MONO_BOLD_FONTS) {
            fonts.push(bold);
        }
    }
    fonts
}

fn read_first(dirs: &[PathBuf], names: &[&str]) -> Option<Arc<[u8]>> {
    for dir in dirs {
        for name in names {
            if let Some(font) = read_named(std::slice::from_ref(dir), name) {
                return Some(font);
            }
        }
    }
    None
}

fn read_named(dirs: &[PathBuf], name: &str) -> Option<Arc<[u8]>> {
    for dir in dirs {
        let Ok(bytes) = std::fs::read(dir.join(name)) else { continue };
        if is_sfnt(&bytes) {
            return Some(Arc::from(bytes));
        }
    }
    None
}

fn is_sfnt(bytes: &[u8]) -> bool {
    bytes.starts_with(&[0, 1, 0, 0])
        || bytes.starts_with(b"OTTO")
        || bytes.starts_with(b"ttcf")
        || bytes.starts_with(b"true")
        || bytes.starts_with(b"typ1")
}

#[cfg(target_os = "windows")]
fn font_dirs() -> Vec<PathBuf> {
    let mut dirs = Vec::new();
    if let Some(root) = std::env::var_os("SystemRoot").or_else(|| std::env::var_os("WINDIR")) {
        dirs.push(PathBuf::from(root).join("Fonts"));
    }
    if let Some(local) = std::env::var_os("LOCALAPPDATA") {
        dirs.push(PathBuf::from(local).join("Microsoft").join("Windows").join("Fonts"));
    } else if let Some(profile) = std::env::var_os("USERPROFILE") {
        dirs.push(PathBuf::from(profile).join("AppData").join("Local").join("Microsoft").join("Windows").join("Fonts"));
    } else if let (Some(drive), Some(path)) = (std::env::var_os("HOMEDRIVE"), std::env::var_os("HOMEPATH")) {
        let mut profile = PathBuf::from(drive);
        profile.push(path);
        dirs.push(profile.join("AppData").join("Local").join("Microsoft").join("Windows").join("Fonts"));
    }
    dirs
}

#[cfg(not(target_os = "windows"))]
fn font_dirs() -> Vec<PathBuf> {
    let mut dirs = vec![
        PathBuf::from("/usr/share/fonts"),
        PathBuf::from("/usr/local/share/fonts"),
        PathBuf::from("/Library/Fonts"),
        PathBuf::from("/System/Library/Fonts"),
    ];
    if let Some(home) = std::env::var_os("HOME") {
        let home = PathBuf::from(home);
        dirs.push(home.join("Library").join("Fonts"));
        dirs.push(home.join(".local").join("share").join("fonts"));
        dirs.push(home.join(".fonts"));
    }
    dirs
}
