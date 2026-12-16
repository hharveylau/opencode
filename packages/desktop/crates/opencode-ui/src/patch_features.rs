//! Colour schemes for Markdown code blocks. Fixed palettes are the exact values used by the
//! browser HUD's "Code colors" picker; OpenCode keeps the active appearance theme's syntax colours.

use std::cell::Cell;
use std::hash::{DefaultHasher, Hash, Hasher};
use std::ops::Range;

use rune::{Align, Color, El, TextStyle, col, text};
use rune_kit::syntax::{Highlight, Highlighter, Paint, Syntax, SyntaxTheme};

use crate::palette::{Code, Pal};

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum CodeScheme {
    #[default]
    OpenCode,
    GitHubLight,
    GitHubDark,
    SolarizedLight,
    SolarizedDark,
}

impl CodeScheme {
    pub const ALL: [CodeScheme; 5] = [
        Self::OpenCode,
        Self::GitHubLight,
        Self::GitHubDark,
        Self::SolarizedLight,
        Self::SolarizedDark,
    ];

    pub const fn id(self) -> &'static str {
        match self {
            Self::OpenCode => "opencode",
            Self::GitHubLight => "github-light",
            Self::GitHubDark => "github-dark",
            Self::SolarizedLight => "solarized-light",
            Self::SolarizedDark => "solarized-dark",
        }
    }

    pub const fn label(self) -> &'static str {
        match self {
            Self::OpenCode => "OpenCode",
            Self::GitHubLight => "GitHub Light",
            Self::GitHubDark => "GitHub Dark",
            Self::SolarizedLight => "Solarized Light",
            Self::SolarizedDark => "Solarized Dark",
        }
    }

    pub fn parse(value: Option<&str>) -> Self {
        let Some(value) = value else {
            return Self::OpenCode;
        };
        Self::ALL
            .into_iter()
            .find(|scheme| {
                scheme.id().eq_ignore_ascii_case(value)
                    || scheme.label().eq_ignore_ascii_case(value)
            })
            .unwrap_or(Self::OpenCode)
    }
}

thread_local! {
    static ACTIVE: Cell<CodeScheme> = const { Cell::new(CodeScheme::OpenCode) };
}

pub fn active() -> CodeScheme {
    ACTIVE.with(Cell::get)
}

pub fn set_active(scheme: CodeScheme) {
    ACTIVE.with(|active| active.set(scheme));
}

#[derive(Clone, Copy, Debug)]
pub struct Colors {
    pub bg: Color,
    pub fg: Color,
    pub primitive: Color,
    pub string: Color,
    pub constant: Color,
    pub variable: Color,
    pub keyword: Color,
    pub ty: Color,
    pub comment: Color,
    pub operator: Color,
    pub property: Color,
    pub punctuation: Color,
}

fn color(value: &str) -> Color {
    rune::color::hex(value).unwrap_or(Color::TRANSPARENT)
}

fn palette(bg: &str, fg: &str, tokens: [&str; 10]) -> Colors {
    Colors {
        bg: color(bg),
        fg: color(fg),
        primitive: color(tokens[0]),
        string: color(tokens[1]),
        constant: color(tokens[2]),
        variable: color(tokens[3]),
        keyword: color(tokens[4]),
        ty: color(tokens[5]),
        comment: color(tokens[6]),
        operator: color(tokens[7]),
        property: color(tokens[8]),
        punctuation: color(tokens[9]),
    }
}

/// The fixed palettes, in the browser HUD's role order:
/// background, foreground, primitive, string, constant, variable, keyword, type, comment,
/// operator, property, punctuation.
pub fn fixed(scheme: CodeScheme) -> Option<Colors> {
    match scheme {
        CodeScheme::OpenCode => None,
        CodeScheme::GitHubLight => Some(palette(
            "#ffffff",
            "#24292f",
            [
                "#8250df", "#0a3069", "#0550ae", "#953800", "#cf222e", "#116329", "#6e7781",
                "#cf222e", "#0550ae", "#24292f",
            ],
        )),
        CodeScheme::GitHubDark => Some(palette(
            "#0d1117",
            "#c9d1d9",
            [
                "#d2a8ff", "#a5d6ff", "#79c0ff", "#ffa657", "#ff7b72", "#7ee787", "#8b949e",
                "#ff7b72", "#79c0ff", "#c9d1d9",
            ],
        )),
        CodeScheme::SolarizedLight => Some(palette(
            "#fdf6e3",
            "#586e75",
            [
                "#268bd2", "#2aa198", "#d33682", "#b58900", "#859900", "#b58900", "#657b83",
                "#859900", "#268bd2", "#586e75",
            ],
        )),
        CodeScheme::SolarizedDark => Some(palette(
            "#002b36",
            "#93a1a1",
            [
                "#268bd2", "#2aa198", "#d33682", "#b58900", "#859900", "#b58900", "#839496",
                "#859900", "#268bd2", "#93a1a1",
            ],
        )),
    }
}

pub fn code() -> Option<Code> {
    let c = fixed(active())?;
    Some(Code {
        comment: c.comment,
        string: c.string,
        keyword: c.keyword,
        primitive: c.primitive,
        property: c.property,
        ty: c.ty,
        constant: c.constant,
        punctuation: c.punctuation,
        variable: c.variable,
        parameter: c.fg,
        info: c.string,
        operator: c.operator,
        regexp: c.string,
    })
}

pub fn markdown_code_bg(pal: &Pal) -> Color {
    fixed(active()).map_or(pal.code_bg, |c| c.bg)
}

pub fn markdown_code_fg(pal: &Pal) -> Color {
    fixed(active()).map_or(pal.syntax.parameter, |c| c.fg)
}

pub fn markdown_syntax(pal: &Pal, base: SyntaxTheme) -> SyntaxTheme {
    code().map_or_else(
        || pal.syntax.syntax(base, pal.diff_add, pal.diff_del),
        |code| code.syntax(base, pal.diff_add, pal.diff_del),
    )
}

/// Stable memo stamp for the current palette.
pub fn stamp() -> &'static str {
    active().id()
}

/// Fork-owned display-math renderer: keeps Rune's rendered bitmap and lays a transparent,
/// selectable copy of its TeX source over the same box so drag selection copies the equation.
pub fn math_block(
    source: &str,
    ctx: &rune_kit::markdown::FenceContext<'_>,
    selection: Color,
) -> Option<El> {
    let source = source.trim();
    if source.is_empty() {
        return None;
    }
    let mut fence = String::from("```");
    while source.contains(&fence) {
        fence.push('`');
    }
    let doc = format!("{fence}math\n{source}\n{fence}");
    let mut style = ctx.style.clone().code_margin(0.0, 0.0);
    if let Some(width) = ctx.available_width {
        style = style.text_width(width);
    }
    let rendered = rune_kit::Markdown::new(doc).scroll_wide(ctx.scroll_wide).render(&style);
    let overlay = text(source.to_owned())
        .font(TextStyle::new(10.0, 400.0).lh(12.0))
        .color(Color::TRANSPARENT)
        .wrap_anywhere()
        .pin(Some(0.0), Some(0.0), Some(0.0), Some(0.0))
        .clip_y()
        .align(Align::Center)
        .align_y(Align::Center)
        .copy_breaks(2, 2)
        .selectable(true)
        .selection_color(selection);
    let mut h = DefaultHasher::new();
    (source, ctx.index).hash(&mut h);
    Some(
        col()
            .key(format!("fork-math-{:016x}", h.finish()))
            .w_full()
            .child(rendered)
            .child(overlay),
    )
}
pub fn markdown_highlighter() -> Highlighter {
    Highlighter::new(|lang, code| match lang {
        Some(lang) if lang.trim().eq_ignore_ascii_case("mlir") => mlir(code),
        _ => Highlighter::builtin().highlight(lang, code).to_vec(),
    })
}

fn push(out: &mut Vec<Highlight>, start: usize, end: usize, kind: Syntax) {
    if start < end {
        out.push((start..end, Paint::Kind(kind)));
    }
}

fn mlir(code: &str) -> Vec<Highlight> {
    let bytes = code.as_bytes();
    let mut out = Vec::new();
    let mut i = 0;
    let mut line_start = true;
    let mut after_percent = false;
    let mut after_equals = false;
    let mut attr_depth = 0usize;

    while i < bytes.len() {
        let b = bytes[i];
        if b == b'\n' {
            i += 1;
            line_start = true;
            after_percent = false;
            after_equals = false;
            continue;
        }
        if b.is_ascii_whitespace() {
            i += 1;
            continue;
        }
        if b == b'/' && bytes.get(i + 1) == Some(&b'/') {
            let start = i;
            while i < bytes.len() && bytes[i] != b'\n' {
                i += 1;
            }
            push(&mut out, start, i, Syntax::Comment);
            continue;
        }
        if b == b'"' {
            let start = i;
            i += 1;
            while i < bytes.len() {
                if bytes[i] == b'\\' {
                    i += 2;
                    continue;
                }
                if bytes[i] == b'"' {
                    i += 1;
                    break;
                }
                if bytes[i] == b'\n' {
                    break;
                }
                i += 1;
            }
            push(&mut out, start, i.min(bytes.len()), Syntax::String);
            line_start = false;
            continue;
        }
        if b == b'{' {
            attr_depth += 1;
            push(&mut out, i, i + 1, Syntax::Punctuation);
            i += 1;
            line_start = false;
            continue;
        }
        if b == b'}' {
            attr_depth = attr_depth.saturating_sub(1);
            push(&mut out, i, i + 1, Syntax::Punctuation);
            i += 1;
            line_start = false;
            continue;
        }
        if b == b'%' || b == b'@' || b == b'!' || b == b'#' {
            let sigil = b;
            let start = i;
            i += 1;
            let name_start = i;
            while i < bytes.len() && is_ident_byte(bytes[i]) {
                i += 1;
            }
            let kind = match sigil {
                b'%' => Syntax::Variable,
                b'@' => Syntax::Function,
                b'^' => Syntax::Keyword,
                b'!' => Syntax::Type,
                _ => Syntax::Number,
            };
            if name_start == i {
                push(&mut out, start, i, Syntax::Punctuation);
            } else {
                push(&mut out, start, i, kind);
            }
            if sigil == b'%' && i < bytes.len() && bytes[i] == b'=' && !after_percent {
                after_equals = true;
            }
            after_percent = sigil == b'%';
            line_start = false;
            continue;
        }
        if b.is_ascii_digit()
            || (b == b'-'
                && bytes
                    .get(i + 1)
                    .is_some_and(|c| c.is_ascii_digit() || *c == b'.'))
        {
            let start = i;
            i += 1;
            while i < bytes.len()
                && (bytes[i].is_ascii_alphanumeric() || matches!(bytes[i], b'.' | b'_' | b'x'))
            {
                i += 1;
            }
            push(&mut out, start, i, Syntax::Number);
            line_start = false;
            continue;
        }
        if b == b'-' && bytes.get(i + 1) == Some(&b'>') {
            push(&mut out, i, i + 2, Syntax::Punctuation);
            i += 2;
            line_start = false;
            continue;
        }
        if b == b'=' {
            push(&mut out, i, i + 1, Syntax::Operator);
            i += 1;
            after_equals = true;
            line_start = false;
            continue;
        }
        if matches!(
            b,
            b'(' | b')' | b'[' | b']' | b'<' | b'>' | b',' | b':' | b';'
        ) {
            let kind = if b == b'<' || b == b'>' {
                Syntax::Type
            } else {
                Syntax::Punctuation
            };
            push(&mut out, i, i + 1, kind);
            i += 1;
            line_start = false;
            continue;
        }
        if b.is_ascii_alphabetic() || b == b'_' {
            let start = i;
            i += 1;
            while i < bytes.len() && is_ident_byte(bytes[i]) {
                i += 1;
            }
            let word = &code[start..i];
            let kind = classify(
                word,
                line_start,
                after_equals,
                attr_depth > 0,
                bytes.get(i) == Some(&b'='),
            );
            push(&mut out, start, i, kind);
            if kind != Syntax::Function {
                line_start = false;
            }
            after_equals = false;
            continue;
        }
        i += 1;
        line_start = false;
    }
    out
}

fn classify(
    word: &str,
    line_start: bool,
    after_equals: bool,
    in_attrs: bool,
    before_equals: bool,
) -> Syntax {
    if matches!(
        word,
        "true" | "false" | "unit" | "affine_map" | "affine_set" | "dense" | "opaque" | "sparse"
    ) {
        return Syntax::Number;
    }
    if in_attrs && before_equals {
        return Syntax::Variable;
    }
    if after_equals || line_start {
        return Syntax::Function;
    }
    if matches!(
        word,
        "index"
            | "none"
            | "f16"
            | "f32"
            | "f64"
            | "f80"
            | "f128"
            | "bf16"
            | "tensor"
            | "memref"
            | "vector"
            | "complex"
            | "tuple"
            | "i1"
            | "i8"
            | "i16"
            | "i32"
            | "i64"
            | "i128"
    ) || (word.starts_with('i') && word[1..].bytes().all(|b| b.is_ascii_digit()))
        || (matches!(
            word,
            "ui8" | "ui16" | "ui32" | "ui64" | "si8" | "si16" | "si32" | "si64"
        ))
    {
        return Syntax::Type;
    }
    if matches!(
        word,
        "module"
            | "func"
            | "return"
            | "scf"
            | "for"
            | "if"
            | "else"
            | "arith"
            | "memref"
            | "tensor"
            | "vector"
            | "linalg"
            | "tosa"
            | "affine"
    ) {
        return Syntax::Keyword;
    }
    if word.starts_with('^') {
        return Syntax::Keyword;
    }
    Syntax::Keyword
}

fn is_ident_byte(b: u8) -> bool {
    b.is_ascii_alphanumeric() || matches!(b, b'_' | b'.' | b'$' | b'^' | b'-')
}

#[allow(dead_code)]
fn _range(_: Range<usize>) {}
