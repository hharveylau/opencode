//! Image magic-byte format allow-listing and header-only upright dimension sniffing.
//!
//! Probes upright dimensions (including PNG `eXIf`, JPEG APP1, WebP `EXIF`, and AVIF `irot`
//! orientation) through `rune::probe_raster` across both native and `wasm32` targets, and parses
//! SVG root `width`/`height` (absolute lengths) or `viewBox` fallback without decoding pixels.

/// Upright header dimensions `(width, height)` without decoding pixels. For SVG this is the
/// document's natural CSS-pixel size (root absolute `width`/`height`, else `viewBox`).
pub(super) fn dimensions(bytes: &[u8]) -> Option<[u32; 2]> {
    if let Some(size) = svg_dimensions(bytes) {
        return Some(size);
    }
    let limits = rune::ImageLimits::new()
        .with_max_source_side(u32::MAX)
        .with_max_source_pixels(u64::MAX);
    let info = rune::probe_raster(bytes, limits).ok()?;
    Some(info.upright_size.unwrap_or(info.encoded_size))
}

/// Sniffs `bytes` against an explicit allow-list of safe raster image formats. Never trusts a
/// URL or attachment extension.
pub(super) fn image_ext(bytes: &[u8]) -> Option<&'static str> {
    if bytes.starts_with(b"\x89PNG\r\n\x1a\n") {
        Some("png")
    } else if bytes.starts_with(&[0xFF, 0xD8, 0xFF]) {
        Some("jpg")
    } else if bytes.starts_with(b"GIF87a") || bytes.starts_with(b"GIF89a") {
        Some("gif")
    } else if bytes.len() >= 12 && &bytes[0..4] == b"RIFF" && &bytes[8..12] == b"WEBP" {
        Some("webp")
    } else if bytes.starts_with(b"BM") {
        Some("bmp")
    } else if bytes.starts_with(&[0x00, 0x00, 0x01, 0x00]) {
        Some("ico")
    } else {
        avif_ext(bytes)
    }
}

fn avif_ext(bytes: &[u8]) -> Option<&'static str> {
    (bytes.len() >= 12 && &bytes[4..8] == b"ftyp" && matches!(&bytes[8..12], b"avif" | b"avis"))
        .then_some("avif")
}

pub(super) fn root_is_svg(bytes: &[u8]) -> bool {
    find_svg_tag(bytes).is_some()
}

fn svg_dimensions(bytes: &[u8]) -> Option<[u32; 2]> {
    let tag_end = find_svg_tag(bytes)?;
    parse_svg_tag(bytes, tag_end)
}

fn find_svg_tag(bytes: &[u8]) -> Option<usize> {
    let mut i = if bytes.starts_with(&[0xef, 0xbb, 0xbf]) { 3 } else { 0 };
    loop {
        i = skip_ws(bytes, i);
        if i >= bytes.len() || bytes[i] != b'<' {
            return None;
        }
        if bytes[i..].starts_with(b"<!--") {
            i = find_seq(bytes, b"-->", i + 4).map_or(bytes.len(), |end| end + 3);
            continue;
        }
        if bytes[i..].starts_with(b"<?") {
            i = find_seq(bytes, b"?>", i + 2).map_or(bytes.len(), |end| end + 2);
            continue;
        }
        if bytes[i..].starts_with(b"<!") {
            i = skip_declaration(bytes, i + 2);
            continue;
        }
        if bytes[i..].starts_with(b"</") {
            return None;
        }
        let name_start = i + 1;
        let mut j = name_start;
        while j < bytes.len() && !is_tag_sep(bytes[j]) {
            j += 1;
        }
        return bytes[name_start..j].eq_ignore_ascii_case(b"svg").then_some(j);
    }
}

fn parse_svg_tag(bytes: &[u8], mut i: usize) -> Option<[u32; 2]> {
    let (mut width, mut height, mut viewbox) = (None, None, None);
    while i < bytes.len() {
        i = skip_ws(bytes, i);
        if i >= bytes.len() {
            return None;
        }
        if bytes[i] == b'>' || bytes[i..].starts_with(b"/>") {
            break;
        }
        if bytes[i] == b'/' {
            i += 1;
            continue;
        }
        if bytes[i..].starts_with(b"<!--") {
            i = find_seq(bytes, b"-->", i + 4).map_or(bytes.len(), |end| end + 3);
            continue;
        }
        let name_start = i;
        while i < bytes.len() && !is_attr_sep(bytes[i]) {
            i += 1;
        }
        if i == name_start {
            i += 1;
            continue;
        }
        let name = &bytes[name_start..i];
        i = skip_ws(bytes, i);
        if bytes.get(i) != Some(&b'=') {
            continue;
        }
        i = skip_ws(bytes, i + 1);
        let (start, end) = match bytes.get(i) {
            Some(&quote @ (b'"' | b'\'')) => {
                let start = i + 1;
                let end = find_byte(bytes, quote, start)?;
                i = end + 1;
                (start, end)
            }
            Some(_) => {
                let start = i;
                while i < bytes.len() && !bytes[i].is_ascii_whitespace() && !matches!(bytes[i], b'>' | b'/') {
                    i += 1;
                }
                (start, i)
            }
            None => return None,
        };
        let value = &bytes[start..end];
        if name.eq_ignore_ascii_case(b"width") {
            width = parse_css_length(value);
        } else if name.eq_ignore_ascii_case(b"height") {
            height = parse_css_length(value);
        } else if name.eq_ignore_ascii_case(b"viewBox") {
            viewbox = parse_view_box(value);
        }
    }
    match (width, height) {
        (Some(w), Some(h)) => Some([to_dimension(w), to_dimension(h)]),
        _ => viewbox.map(|(w, h)| [to_dimension(w), to_dimension(h)]),
    }
}

fn parse_css_length(raw: &[u8]) -> Option<f32> {
    let value = trim_ascii(raw);
    if value.is_empty() || value.contains(&b'%') {
        return None;
    }
    const UNITS: [(&[u8], f32); 6] = [
        (b"px", 1.0),
        (b"pt", 4.0 / 3.0),
        (b"pc", 16.0),
        (b"in", 96.0),
        (b"cm", 96.0 / 2.54),
        (b"mm", 96.0 / 25.4),
    ];
    let mut digits = value;
    let mut factor = 1.0f32;
    if let Some(&(unit, scale)) = UNITS
        .iter()
        .find(|&&(unit, _)| value.len() > unit.len() && value[value.len() - unit.len()..].eq_ignore_ascii_case(unit))
    {
        digits = &value[..value.len() - unit.len()];
        factor = scale;
    } else if value.iter().any(|b| b.is_ascii_alphabetic()) {
        return None;
    }
    let text = std::str::from_utf8(digits).ok()?;
    let parsed: f32 = text.trim().parse().ok()?;
    let parsed = parsed * factor;
    (parsed.is_finite() && parsed > 0.0).then_some(parsed)
}

fn parse_view_box(raw: &[u8]) -> Option<(f32, f32)> {
    let bytes = raw;
    let mut numbers = [0f32; 4];
    let mut count = 0usize;
    let mut i = 0usize;
    while i < bytes.len() {
        while i < bytes.len() && (bytes[i].is_ascii_whitespace() || bytes[i] == b',') {
            i += 1;
        }
        if i >= bytes.len() {
            break;
        }
        let start = i;
        while i < bytes.len() && !bytes[i].is_ascii_whitespace() && bytes[i] != b',' {
            i += 1;
        }
        if count >= numbers.len() {
            return None;
        }
        let token = std::str::from_utf8(&bytes[start..i]).ok()?;
        let number: f32 = token.parse().ok()?;
        if !number.is_finite() {
            return None;
        }
        numbers[count] = number;
        count += 1;
    }
    (count == 4 && numbers[2] > 0.0 && numbers[3] > 0.0).then_some((numbers[2], numbers[3]))
}

fn to_dimension(value: f32) -> u32 {
    value.round().clamp(1.0, 1_000_000.0) as u32
}

fn skip_declaration(bytes: &[u8], mut i: usize) -> usize {
    let mut quote = None;
    let mut bracket = 0usize;
    while i < bytes.len() {
        let byte = bytes[i];
        if let Some(q) = quote {
            if byte == q {
                quote = None;
            }
            i += 1;
            continue;
        }
        match byte {
            b'"' | b'\'' => quote = Some(byte),
            b'[' => bracket += 1,
            b']' => bracket = bracket.saturating_sub(1),
            b'>' if bracket == 0 => return i + 1,
            _ => {}
        }
        i += 1;
    }
    bytes.len()
}

fn skip_ws(bytes: &[u8], mut i: usize) -> usize {
    while i < bytes.len() && bytes[i].is_ascii_whitespace() {
        i += 1;
    }
    i
}

fn is_tag_sep(byte: u8) -> bool {
    byte.is_ascii_whitespace() || matches!(byte, b'>' | b'/')
}

fn is_attr_sep(byte: u8) -> bool {
    byte.is_ascii_whitespace() || matches!(byte, b'=' | b'>' | b'/' | b'"' | b'\'')
}

fn trim_ascii(mut bytes: &[u8]) -> &[u8] {
    while let Some((&first, rest)) = bytes.split_first() {
        if first.is_ascii_whitespace() {
            bytes = rest;
        } else {
            break;
        }
    }
    while let Some((&last, rest)) = bytes.split_last() {
        if last.is_ascii_whitespace() {
            bytes = rest;
        } else {
            break;
        }
    }
    bytes
}

fn find_byte(bytes: &[u8], needle: u8, from: usize) -> Option<usize> {
    bytes.get(from..)?.iter().position(|&b| b == needle).map(|i| from + i)
}

fn find_seq(bytes: &[u8], needle: &[u8], from: usize) -> Option<usize> {
    if from > bytes.len() {
        return None;
    }
    bytes[from..]
        .windows(needle.len())
        .position(|window| window == needle)
        .map(|i| from + i)
}
