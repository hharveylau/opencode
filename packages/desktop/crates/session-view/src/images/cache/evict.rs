//! Eviction, size-cap, and cleanup helpers for `MediaStore`'s media caches.

use std::collections::{HashMap, hash_map::Entry};
use std::hash::BuildHasher;
use std::sync::{Arc, Mutex};

use rustc_hash::FxHashMap;

use super::super::budget;
use super::super::{Fetched, MediaGarbage, PreparedImage, shows};
use super::{MAX_META_ENTRIES, RefSlot, SINGLE_THUMB_MAX_PT, THUMB_MAX_PT};

/// Clears `map` once it exceeds `MAX_META_ENTRIES` and releases its bucket table.
pub(crate) fn cap_map<K: Eq + std::hash::Hash, V, S: BuildHasher>(map: &mut HashMap<K, V, S>) {
    if map.len() > MAX_META_ENTRIES { map.clear(); map.shrink_to_fit(); }
}

/// Removes every entry matching `is_match` once their count exceeds `max`.
pub(crate) fn cap_matching<K: Eq + std::hash::Hash, V, S: BuildHasher>(map: &mut HashMap<K, V, S>, max: usize, mut is_match: impl FnMut(&V) -> bool) -> bool {
    if map.values().filter(|v| is_match(v)).count() > max { map.retain(|_, v| !is_match(v)); true } else { false }
}

/// Evicts entries from `map` in ascending `key_of` order until `*total <= budget` or no
/// eligible entry remains, cloning only the selected victim key per iteration.
pub(crate) fn evict_lru_while<K: Eq + std::hash::Hash + Clone, V, S: BuildHasher, O: Ord + Copy>(
    map: &mut HashMap<K, V, S>, total: &mut usize, budget: usize,
    mut key_of: impl FnMut(&K, &V) -> Option<O>,
    mut evict: impl FnMut(&mut HashMap<K, V, S>, K) -> usize,
) {
    while *total > budget {
        let Some(victim) = map.iter().filter_map(|(k, v)| key_of(k, v).map(|o| (k, o))).min_by_key(|(_, o)| *o).map(|(k, _)| k.clone()) else { break };
        *total = total.saturating_sub(evict(map, victim));
    }
}

/// Releases excess hash-table bucket capacity once a map shrinks well below its allocation.
pub(crate) fn shrink_map<K: Eq + std::hash::Hash, V, S: BuildHasher>(map: &mut HashMap<K, V, S>, floor: usize) {
    if map.capacity() > map.len().saturating_mul(2).saturating_add(floor) { map.shrink_to(map.len().max(floor)); }
}

/// Drops inline cache entries that have no external `Attachment` references left, discounting
/// internal clones shared with `refs` or demoted `Fetched::Ready` slots (which otherwise pinned
/// promoted composer pastes in `images` forever).
pub(crate) fn prune_orphan_inline(
    images: &mut FxHashMap<(usize, usize), super::super::InlineEntry>, refs: &FxHashMap<String, RefSlot>,
    media_state: &Mutex<FxHashMap<String, Fetched>>, garbage: &mut MediaGarbage,
) {
    if images.is_empty() { return; }
    let needs_ref_scan = !refs.is_empty() && images.values().any(|e| {
        let (own, c) = (e.prepared.self_byte_refs(), Arc::strong_count(&e.prepared.bytes));
        // A paste maps to one content hash: its slot, reload source and Ready clone.
        c > own && c <= own + 3
    });
    if !needs_ref_scan {
        garbage.inlines.extend(images.extract_if(|_, e| Arc::strong_count(&e.prepared.bytes) <= e.prepared.self_byte_refs()).map(|(_, e)| e));
        return;
    }
    let state = media_state.lock().unwrap_or_else(|e| e.into_inner());
    garbage.inlines.extend(images.extract_if(|_, e| {
        let own = e.prepared.self_byte_refs();
        let count = Arc::strong_count(&e.prepared.bytes);
        if count <= own { return true; }
        let mut in_refs = 0;
        let mut sources = rustc_hash::FxHashSet::default();
        for s in refs.values().filter(|s| Arc::ptr_eq(s.bytes(), &e.prepared.bytes)) {
            in_refs += 1;
            if let RefSlot::Decoded { image, thumb, .. } = s {
                for source in thumb.sources(image) {
                    if !e.prepared.thumb.sources(&e.prepared.image).any(|img| img.id() == source.id()) {
                        sources.insert(source.id());
                    }
                }
            }
        }
        if in_refs == 0 { return false; }
        let in_ready = state.values().filter(|v| matches!(v, Fetched::Ready(b) if Arc::ptr_eq(&b, &e.prepared.bytes))).count();
        count <= own + in_refs + sources.len() + in_ready
    }).map(|(_, e)| e));
}

/// Looks up an inline entry whose SHA-256 matches `hash`, removing it on transfer when no
/// external `Attachment` still owns its bytes so `images` and `refs` do not pin each other.
pub(crate) fn take_inline_copy(
    images: &mut FxHashMap<(usize, usize), super::super::InlineEntry>, shas: &mut FxHashMap<rune::ImageId, String>, hash: &str,
) -> Option<PreparedImage> {
    use sha2::{Digest, Sha256};
    cap_map(shas);
    let key = images.iter().find_map(|(&k, e)| {
        let digest = shas.entry(e.prepared.image.id()).or_insert_with(|| format!("{:x}", Sha256::digest(&e.prepared.bytes)));
        (digest == hash).then_some(k)
    })?;
    let Entry::Occupied(occ) = images.entry(key) else { return None };
    if Arc::strong_count(&occ.get().prepared.bytes) > occ.get().prepared.self_byte_refs() { return Some(occ.get().prepared.clone()); }
    let e = occ.remove();
    shas.remove(&e.prepared.image.id());
    Some(e.prepared)
}

/// Shrinks `MediaStore`'s auxiliary hash tables back toward `floor`.
pub(crate) fn shrink_store_tables(
    images: &mut FxHashMap<(usize, usize), super::super::InlineEntry>, refs: &mut FxHashMap<String, RefSlot>,
    ref_sizes: &mut FxHashMap<String, [u32; 2]>, shas: &mut FxHashMap<rune::ImageId, String>, floor: usize,
) {
    shrink_map(images, floor);
    shrink_map(refs, floor);
    shrink_map(ref_sizes, floor);
    shrink_map(shas, floor);
}

fn shown_in_slice(files: &[opencode_kit::model::Attachment]) -> usize {
    files.iter().filter(|f| shows(std::slice::from_ref(f))).count()
}

/// Thumbnail target logical size for a slice of attachments (320 pt for a lone image tile,
/// matching `thumbnail_size`; 480 pt for multi-image bento grids).
pub(crate) fn slice_max_pt(files: &[opencode_kit::model::Attachment]) -> f32 { if shown_in_slice(files) == 1 { SINGLE_THUMB_MAX_PT } else { THUMB_MAX_PT } }

/// Thumbnail target logical size across an assistant message's tool parts (320 pt only when the
/// whole message holds 1 shown image, since sibling tool calls merge into one bento gallery).
pub(crate) fn assistant_max_pt(parts: &[opencode_kit::model::Part]) -> f32 {
    let count: usize = parts.iter().filter_map(|p| match p { opencode_kit::model::Part::Tool(t) => Some(shown_in_slice(t.files())), _ => None }).sum();
    if count == 1 { SINGLE_THUMB_MAX_PT } else { THUMB_MAX_PT }
}

/// Whether `last_frame` is the current or immediately preceding render frame (protects later
/// visible rows that have not yet run on frame `N` when an earlier row triggers eviction).
pub(crate) fn is_recent_frame(last_frame: u64, cur_frame: Option<u64>) -> bool {
    cur_frame.is_some_and(|cur| last_frame > 0 && last_frame.saturating_add(1) >= cur)
}

/// Total decoded CPU pixel weight across inline attachments and `media:` refs.
pub(crate) fn pixel_bytes(images: &FxHashMap<(usize, usize), super::super::InlineEntry>, refs: &FxHashMap<String, RefSlot>) -> usize {
    images.values().map(super::super::InlineEntry::weight).fold(0usize, usize::saturating_add)
        .saturating_add(refs.values().map(RefSlot::pixel_weight).fold(0usize, usize::saturating_add))
}

/// The tab switch fast path must use the same byte and minimum-handle charges as eviction.
pub(crate) fn reload_bytes(images: &FxHashMap<(usize, usize), super::super::InlineEntry>, refs: &FxHashMap<String, RefSlot>) -> usize {
    images.values().map(|e| e.prepared.reload_charge())
        .chain(refs.values().map(RefSlot::reload_charge)).fold(0usize, usize::saturating_add)
}

/// Total retained encoded bytes across `media:` ref slots.
pub(crate) fn ref_bytes(refs: &FxHashMap<String, RefSlot>) -> usize { refs.values().map(|s| s.bytes().len()).sum() }

/// Evicts least-recently-used decoded thumbnails across `images` and `refs` until total decoded
/// pixel weight fits `budget`, never evicting `pin` or any image touched on `cur_frame`.
pub(crate) fn evict_pixels(
    images: &mut FxHashMap<(usize, usize), super::super::InlineEntry>, refs: &mut FxHashMap<String, RefSlot>,
    budget: usize, pin: super::super::budget::Pin<'_>, cur_frame: Option<u64>, garbage: &mut MediaGarbage,
) -> Vec<(String, Arc<[u8]>)> {
    let (mut total, mut demoted) = (pixel_bytes(images, refs), Vec::new());
    let mut reload = reload_bytes(images, refs);
    let reload_limit = if budget == 0 { 0 } else { budget::RELOAD_BYTES };
    while total > budget || reload > reload_limit {
        let trim_reload = reload > reload_limit;
        let oldest_inline = images.iter()
            .filter(|(_, e)| {
                let has_reload = e.prepared.reload_charge() > 0;
                (trim_reload && has_reload) || (total > budget && (!has_reload || e.weight() > 0))
            })
            .filter(|(k, e)| !pin.matches_inline(**k) && !is_recent_frame(e.last_frame, cur_frame))
            .min_by_key(|(_, e)| e.last_used).map(|(&k, e)| (k, e.last_used));
        let oldest_ref = refs.iter()
            .filter(|(_, s)| (trim_reload && s.reload_charge() > 0) || (total > budget && s.pixel_weight() > 0))
            .filter(|(k, s)| !pin.matches_ref(k.as_str()) && !is_recent_frame(s.last_frame(), cur_frame))
            .min_by_key(|(_, s)| s.last_used()).map(|(k, s)| (k.clone(), s.last_used()));
        if let Some((k, ti)) = oldest_inline
            && oldest_ref.as_ref().is_none_or(|(_, tr)| ti <= *tr)
        {
            if let Some(removed) = images.remove(&k) {
                reload = reload.saturating_sub(removed.prepared.reload_charge());
                total = total.saturating_sub(removed.weight());
                garbage.inlines.push(removed);
            }
        } else if let Some((hash, _)) = oldest_ref {
            if let Some(slot) = refs.get_mut(&hash) {
                reload = reload.saturating_sub(slot.reload_charge());
                let Some((freed, image)) = slot.demote() else { break };
                total = total.saturating_sub(freed);
                garbage.images.push(image);
                demoted.push((hash, slot.bytes().clone()));
            }
        } else {
            break;
        }
    }
    demoted
}

/// Evicts oldest encoded `media:` ref entries once total cached ref bytes exceed `budget`,
/// preferring `Held` entries and never evicting `pin` or any entry touched on `cur_frame`.
pub(crate) fn evict_ref_bytes(
    refs: &mut FxHashMap<String, RefSlot>, budget: usize, pin: super::super::budget::Pin<'_>,
    cur_frame: Option<u64>, garbage: &mut MediaGarbage,
) -> Vec<String> {
    let (mut total, mut dropped) = (ref_bytes(refs), Vec::new());
    evict_lru_while(
        refs, &mut total, budget,
        |k, s| (!pin.matches_ref(k.as_str()) && !is_recent_frame(s.last_frame(), cur_frame)).then(|| (s.reload_charge() > 0 || s.pixel_weight() > 0, s.last_used())),
        |map, hash| map.remove(&hash).map_or(0, |slot| {
            let len = slot.bytes().len();
            garbage.refs.push(slot);
            dropped.push(hash);
            len
        }),
    );
    dropped
}
