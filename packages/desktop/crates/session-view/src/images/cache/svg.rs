//! SVG text rasterization and result caching.
//!
//! Rune's image cache decodes SVGs without app fonts, so `<text>`/`<tspan>` need an isolated
//! `SvgRasterOptions` pass with app-supplied faces. Font bytes and rasterized results are cached:
//! a bounded, thread-safe result cache maps `(content digest, dark, target side, font
//! fingerprint)` to a decoded `Image` handle plus its intrinsic CSS dimensions. Each window/store
//! owns one cache (shared with its `MdStore` and page workers through the `ImageCache` identity)
//! so cached handles never cross windows or wakers.

mod fonts;
mod preprocess;

use std::sync::{Arc, Mutex, Weak};

use rune::{Image, ImageCache, SvgRasterOptions};
use rustc_hash::FxHashMap;
use sha2::{Digest, Sha256};

pub(crate) struct TextSvg {
    pub(crate) image: Image,
    pub(crate) natural: Option<[u32; 2]>,
    pub(crate) font_epoch: u64,
}

/// Decoded mip-chain budget kept while the owning store is active, and the lower watermark applied
/// once the cap is exceeded (hysteresis).
pub(crate) const ACTIVE_CAP: usize = 16 << 20;
const ACTIVE_LOW: usize = 12 << 20;
/// Smaller inactive/rest ceilings; parked/no-surface stores clear the cache.
const TAB_SWITCH_CAP: usize = 12 << 20;
const TAB_SWITCH_LOW: usize = 9 << 20;
const REST_CAP: usize = 4 << 20;
const REST_LOW: usize = 3 << 20;
const MAX_ENTRIES: usize = 64;

#[derive(Clone, PartialEq, Eq, Hash)]
struct SvgKey {
    digest: [u8; 32],
    font: [u8; 32],
    dark: bool,
    max_side: u32,
}

struct Cached {
    image: Image,
    natural: Option<[u32; 2]>,
    estimate: usize,
    last_used: u64,
}

impl Cached {
    fn weight(&self) -> usize {
        let decoded = self.image.decoded_bytes();
        if decoded > 0 { decoded } else { self.estimate }
    }
}

struct Inner {
    entries: FxHashMap<SvgKey, Cached>,
    tick: u64,
    last_font: Option<[u8; 32]>,
    active_dark: Option<bool>,
}

impl Default for Inner {
    fn default() -> Self {
        Self { entries: FxHashMap::default(), tick: 0, last_font: None, active_dark: None }
    }
}

/// Per-store bounded SVG text result cache. Safe to share across UI and worker threads.
#[derive(Default)]
pub(crate) struct SvgCache {
    inner: Mutex<Inner>,
}

impl SvgCache {
    fn get(&self, key: &SvgKey) -> Option<(Image, Option<[u32; 2]>)> {
        let (hit, removed) = {
            let mut inner = self.inner.lock().unwrap_or_else(|e| e.into_inner());
            let removed = if inner.last_font != Some(key.font) {
                inner.last_font = Some(key.font);
                remove_where(&mut inner, |k| k.font != key.font)
            } else {
                Vec::new()
            };
            inner.tick = inner.tick.wrapping_add(1).max(1);
            let tick = inner.tick;
            let hit = inner.entries.get_mut(key).map(|entry| {
                entry.last_used = tick;
                (entry.image.clone(), entry.natural)
            });
            (hit, removed)
        };
        drop_off_ui(removed);
        hit
    }

    fn insert(&self, key: SvgKey, mut entry: Cached, state: fonts::FontState) {
        if !fonts::is_current(state) {
            return;
        }
        let weight = entry.weight();
        if weight > ACTIVE_CAP {
            return;
        }
        entry.estimate = weight;
        let removed = {
            let mut inner = self.inner.lock().unwrap_or_else(|e| e.into_inner());
            if inner.active_dark.is_some_and(|dark| dark != key.dark) {
                return;
            }
            inner.active_dark = Some(key.dark);
            let mut removed = Vec::new();
            if inner.last_font != Some(key.font) {
                inner.last_font = Some(key.font);
                removed.extend(remove_where(&mut inner, |k| k.font != key.font));
            }
            if let Some(old) = inner.entries.remove(&key) {
                removed.push(old);
            }
            inner.tick = inner.tick.wrapping_add(1).max(1);
            let tick = inner.tick;
            entry.last_used = tick;
            inner.entries.insert(key, entry);
            removed.extend(evict(&mut inner, ACTIVE_CAP, ACTIVE_LOW, Some(tick)));
            removed
        };
        drop_off_ui(removed);
    }

    fn trim(&self, cap: usize, low: usize) {
        let removed = {
            let mut inner = self.inner.lock().unwrap_or_else(|e| e.into_inner());
            evict(&mut inner, cap, low, None)
        };
        drop_off_ui(removed);
    }

    pub(crate) fn trim_active(&self) { self.trim(ACTIVE_CAP, ACTIVE_LOW); }
    pub(crate) fn trim_tab_switch(&self) { self.trim(TAB_SWITCH_CAP, TAB_SWITCH_LOW); }
    pub(crate) fn trim_rest(&self) { self.trim(REST_CAP, REST_LOW); }
    pub(crate) fn clear(&self) { self.trim(0, 0); }

    pub(crate) fn retain_dark(&self, dark: bool) {
        let removed = {
            let mut inner = self.inner.lock().unwrap_or_else(|e| e.into_inner());
            inner.active_dark = Some(dark);
            remove_where(&mut inner, |k| k.dark != dark)
        };
        drop_off_ui(removed);
    }

    fn metadata_bytes(&self) -> usize {
        let Ok(inner) = self.inner.try_lock() else { return 0 };
        inner.entries.capacity().saturating_mul(std::mem::size_of::<SvgKey>() + std::mem::size_of::<Cached>() + 1)
    }
}

fn remove_where(inner: &mut Inner, predicate: impl Fn(&SvgKey) -> bool) -> Vec<Cached> {
    let keys: Vec<SvgKey> = inner.entries.keys().filter(|k| predicate(k)).cloned().collect();
    let removed: Vec<Cached> = keys.into_iter().filter_map(|k| inner.entries.remove(&k)).collect();
    shrink_if_sparse(inner);
    removed
}

fn shrink_if_sparse(inner: &mut Inner) {
    if inner.entries.capacity() > inner.entries.len().saturating_mul(2).saturating_add(16) {
        inner.entries.shrink_to(inner.entries.len().max(8));
    }
}

fn evict(inner: &mut Inner, cap: usize, low: usize, protect: Option<u64>) -> Vec<Cached> {
    let mut total: usize = inner.entries.values().map(Cached::weight).fold(0usize, usize::saturating_add);
    let over_weight = total > cap;
    let over_count = inner.entries.len() > MAX_ENTRIES;
    if !over_weight && !over_count {
        return Vec::new();
    }
    let weight_target = if over_weight { low.min(cap) } else { total };
    let count_target = if over_count { MAX_ENTRIES * 3 / 4 } else { inner.entries.len() };
    let mut removed = Vec::new();
    while total > weight_target || inner.entries.len() > count_target {
        let victim = inner
            .entries
            .iter()
            .filter(|(_, v)| protect != Some(v.last_used))
            .min_by_key(|(_, v)| v.last_used)
            .map(|(k, v)| (k.clone(), v.weight()));
        let Some((key, weight)) = victim else { break };
        if let Some(entry) = inner.entries.remove(&key) {
            total = total.saturating_sub(weight);
            removed.push(entry);
        }
    }
    shrink_if_sparse(inner);
    removed
}

fn drop_off_ui(removed: Vec<Cached>) {
    if !removed.is_empty() {
        opencode_ui::drop_off_ui(removed);
    }
}

static CACHE_LINKS: Mutex<Vec<(Weak<ImageCache>, Weak<SvgCache>)>> = Mutex::new(Vec::new());

/// Associates an `ImageCache` (window store, markdown store, or page worker) with its store's
/// SVG cache so decode callers only need the cache they already hold.
pub(crate) fn register(cache: &Arc<ImageCache>, svg: &Arc<SvgCache>) {
    let mut links = CACHE_LINKS.lock().unwrap_or_else(|e| e.into_inner());
    links.retain(|(images, svg_cache)| images.strong_count() > 0 && svg_cache.strong_count() > 0);
    if let Some((_, existing)) = links.iter_mut().find(|(images, _)| images.as_ptr() == Arc::as_ptr(cache)) {
        *existing = Arc::downgrade(svg);
        return;
    }
    links.push((Arc::downgrade(cache), Arc::downgrade(svg)));
}

fn cache_for(cache: &ImageCache) -> Option<Arc<SvgCache>> {
    let mut links = CACHE_LINKS.lock().unwrap_or_else(|e| e.into_inner());
    links.retain(|(images, svg_cache)| images.strong_count() > 0 && svg_cache.strong_count() > 0);
    links
        .iter()
        .find(|(images, _)| images.upgrade().is_some_and(|images| std::ptr::eq(Arc::as_ptr(&images), cache)))
        .and_then(|(_, svg)| svg.upgrade())
}

/// Current font fingerprint epoch after syncing file metadata, for stale worker-result checks.
pub(crate) fn current_font_epoch() -> Option<u64> {
    fonts::current().map(|state| state.epoch)
}

/// Process-wide memory attribution for font bytes and SVG cache/font metadata. Decoded pixels
/// stay owned and charged by Rune's image caches, so they are intentionally excluded here.
pub(crate) fn memory_bytes() -> (usize, usize) {
    let mut seen = std::collections::HashSet::new();
    let mut metadata = fonts::metadata_bytes();
    {
        let links = CACHE_LINKS.lock().unwrap_or_else(|e| e.into_inner());
        for (_, svg) in links.iter() {
            if let Some(svg) = svg.upgrade() {
                let ptr = Arc::as_ptr(&svg).cast::<()>().addr();
                if seen.insert(ptr) {
                    metadata = metadata.saturating_add(svg.metadata_bytes());
                }
            }
        }
    }
    (metadata, fonts::retained_bytes())
}

/// Rasterizes a text-bearing SVG with cached fonts and result handles. Returns `None` for
/// vector-only SVGs, missing fonts, or rasterization failures so callers use Rune's cache path.
pub(super) fn decode_text_svg(
    cache: &ImageCache,
    bytes: &Arc<[u8]>,
    dark: bool,
    natural: Option<[u32; 2]>,
    max_side: u32,
) -> Option<TextSvg> {
    if !preprocess::has_text_elements(bytes) {
        return None;
    }
    let state = fonts::current()?;
    let max_side = if max_side == 0 { 0 } else { max_side.min(4096) };
    let digest: [u8; 32] = Sha256::digest(bytes).into();
    let key = SvgKey { digest, font: state.fingerprint, dark, max_side };
    let svg_cache = cache_for(cache);
    if let Some(svg_cache) = &svg_cache
        && let Some((image, natural)) = svg_cache.get(&key)
    {
        return Some(TextSvg { image, natural, font_epoch: state.epoch });
    }
    let fonts = fonts::load(state)?;
    let mut options = SvgRasterOptions::new(max_side).fallback_family(fonts::FALLBACK_FAMILY);
    for face in &fonts.faces {
        options = options.font_bytes(face.clone());
    }
    let natural = natural.or_else(|| super::dimensions(bytes));
    let prepared = preprocess::prepare_svg(bytes, dark);
    let source = prepared.as_deref().unwrap_or(bytes);
    let (width, height, rgba) = rune::svg_rgba_with_options(source, &options).ok()?;
    let estimate = (width as usize).saturating_mul(height as usize).saturating_mul(16) / 3;
    let image = cache.rgba(width, height, rgba);
    if let Some(svg_cache) = &svg_cache {
        let entry = Cached {
            image: image.clone(),
            natural,
            estimate: estimate.max(4096),
            last_used: 0,
        };
        svg_cache.insert(key, entry, state);
    }
    Some(TextSvg { image, natural, font_epoch: state.epoch })
}
