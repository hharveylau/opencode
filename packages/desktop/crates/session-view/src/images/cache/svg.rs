//! SVG rasterization with text: Rune's image cache decodes SVGs without fonts, so `<text>` and
//! `<tspan>` elements disappear. Text-bearing SVGs are rasterized through `SvgRasterOptions` with
//! app-supplied face bytes instead, then handed to the image cache as straight-alpha RGBA8.

use std::path::PathBuf;
use std::sync::Arc;

use rune::{Image, ImageCache, SvgRasterOptions};

const FALLBACK_FAMILY: &str = "Noto Sans SC";
const SANS_FONTS: &[&str] = &[
    "NotoSansSC-VF.ttf",
    "NotoSansSC-Regular.ttf",
    "NotoSansSC-Regular.otf",
];
const MONO_FONTS: &[&str] = &["UbuntuSansMono-Regular.ttf", "UbuntuSansMono[wght].ttf"];
const MONO_BOLD_FONTS: &[&str] = &["UbuntuSansMono-Bold.ttf"];

/// Rasterizes an SVG through Rune's font-aware path when it contains text elements and the
/// configured faces are available. Returns `None` for vector-only SVGs, missing fonts, or
/// rasterization failures so the caller can use the ordinary `ImageCache` decode.
pub(super) fn decode_text_svg(cache: &ImageCache, bytes: &Arc<[u8]>) -> Option<Image> {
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
    let mapped = map_monospace_family(bytes);
    let source = mapped.as_deref().unwrap_or(bytes);
    let (width, height, rgba) = rune::svg_rgba_with_options(source, &options).ok()?;
    Some(cache.rgba(width, height, rgba))
}

/// Rune has a single fallback family, so generic `monospace` would resolve to Noto Sans SC.
/// Rewrite only font-family declarations/attributes to name the loaded Ubuntu Sans Mono face.
fn map_monospace_family(bytes: &[u8]) -> Option<Vec<u8>> {
    const MONO: &[u8] = b"Ubuntu Sans Mono";
    const NEEDLE: &[u8] = b"font-family";
    let mut out = Vec::new();
    let mut copied = 0;
    let mut search = 0;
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
        for (start, end) in generic_monospace_spans(&bytes[value_start..value_end]) {
            let (start, end) = (value_start + start, value_start + end);
            out.extend_from_slice(&bytes[copied..start]);
            out.extend_from_slice(MONO);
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

/// Byte ranges of standalone `monospace` / `ui-monospace` tokens in a font-family value.
fn generic_monospace_spans(value: &[u8]) -> Vec<(usize, usize)> {
    const TOKENS: [&[u8]; 2] = [b"monospace", b"ui-monospace"];
    let mut spans: Vec<(usize, usize)> = Vec::new();
    for token in TOKENS {
        let mut start = 0;
        while start + token.len() <= value.len() {
            let Some(found) = value[start..].windows(token.len()).position(|w| w.eq_ignore_ascii_case(token)) else { break };
            let begin = start + found;
            let end = begin + token.len();
            let left = begin > 0 && is_ident(value[begin - 1]);
            let right = end < value.len() && is_ident(value[end]);
            if !left && !right && !spans.iter().any(|&(a, b)| begin < b && end > a) {
                spans.push((begin, end));
            }
            start = end;
        }
    }
    spans.sort_unstable();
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
            let Ok(bytes) = std::fs::read(dir.join(name)) else { continue };
            if is_sfnt(&bytes) {
                return Some(Arc::from(bytes));
            }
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
