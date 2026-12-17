//! Process-wide bounded cache of the app-supplied SVG text faces.
//!
//! Font files are ~20 MiB combined on Windows, so reading them on every decode dominated tab
//! switches. The selection (priority order, `is_sfnt` validity) is re-checked from file metadata
//! and a cached 4-byte header probe; unchanged faces share one `Arc<[u8]>` handle.

use std::collections::{HashMap, HashSet};
use std::io::Read;
use std::path::PathBuf;
use std::sync::{Arc, Mutex, OnceLock};
use std::time::UNIX_EPOCH;

use sha2::{Digest, Sha256};

pub(super) const FALLBACK_FAMILY: &str = "Noto Sans SC";
const SANS_FONTS: &[&str] = &[
    "NotoSansSC-VF.ttf",
    "NotoSansSC-Regular.ttf",
    "NotoSansSC-Regular.otf",
];
const UI_SANS_FONTS: &[&str] = &["segoeui.ttf", "seguisb.ttf", "segoeuib.ttf"];
const MONO_FONTS: &[&str] = &["UbuntuSansMono-Regular.ttf", "UbuntuSansMono[wght].ttf"];
const MONO_BOLD_FONTS: &[&str] = &["UbuntuSansMono-Bold.ttf"];

const MAX_LOADED_SETS: usize = 2;
const MAX_FONT_BYTES: usize = 48 << 20;

#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) struct FontState {
    pub(super) fingerprint: [u8; 32],
    pub(super) epoch: u64,
}

pub(super) struct FontSet {
    pub(super) faces: Vec<Arc<[u8]>>,
}

struct FaceStamp {
    path: PathBuf,
    len: u64,
    modified: Option<u128>,
}

struct Probe {
    len: u64,
    modified: Option<u128>,
    valid: bool,
}

struct CachedSet {
    state: FontState,
    set: Arc<FontSet>,
    bytes: usize,
}

struct Inner {
    probes: HashMap<PathBuf, Probe>,
    current: Option<(FontState, Vec<PathBuf>)>,
    loaded: Vec<CachedSet>,
    next_epoch: u64,
}

impl Inner {
    fn new() -> Self {
        Self { probes: HashMap::new(), current: None, loaded: Vec::new(), next_epoch: 1 }
    }
}

static INNER: OnceLock<Mutex<Inner>> = OnceLock::new();

fn cache() -> &'static Mutex<Inner> {
    INNER.get_or_init(|| Mutex::new(Inner::new()))
}

/// Syncs the resolved font selection against file metadata and returns the current fingerprint and
/// epoch, or `None` when no usable faces exist (callers fall back to Rune's fontless decode).
pub(super) fn current() -> Option<FontState> {
    let mut guard = cache().lock().unwrap_or_else(|e| e.into_inner());
    let faces = discover(&mut guard.probes);
    if faces.is_empty() {
        guard.current = None;
        guard.loaded.clear();
        return None;
    }
    let fingerprint = fingerprint_of(&faces);
    if let Some((state, _)) = &guard.current
        && state.fingerprint == fingerprint
    {
        return Some(*state);
    }
    let epoch = guard.next_epoch;
    guard.next_epoch = guard.next_epoch.wrapping_add(1).max(1);
    let state = FontState { fingerprint, epoch };
    guard.current = Some((state, faces.iter().map(|f| f.path.clone()).collect()));
    guard.loaded.clear();
    Some(state)
}

/// True when `state` still matches the process-wide resolved font selection (no metadata probe).
pub(super) fn is_current(state: FontState) -> bool {
    cache()
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .current
        .as_ref()
        .is_some_and(|(cur, _)| cur.fingerprint == state.fingerprint && cur.epoch == state.epoch)
}

/// Loads the face bytes for `state`, cloning cached `Arc` handles or reading the files once on a
/// miss. Reads happen outside the global lock.
pub(super) fn load(state: FontState) -> Option<Arc<FontSet>> {
    let paths = {
        let guard = cache().lock().unwrap_or_else(|e| e.into_inner());
        if let Some(hit) = guard.loaded.iter().find(|c| c.state.fingerprint == state.fingerprint && c.state.epoch == state.epoch) {
            return Some(hit.set.clone());
        }
        let (cur, paths) = guard.current.as_ref()?;
        if cur.fingerprint != state.fingerprint {
            return None;
        }
        paths.clone()
    };
    let mut faces = Vec::with_capacity(paths.len());
    for path in &paths {
        let bytes = std::fs::read(path).ok()?;
        if !is_sfnt(&bytes) {
            return None;
        }
        faces.push(Arc::<[u8]>::from(bytes));
    }
    if faces.is_empty() {
        return None;
    }
    let bytes = faces.iter().map(|f| f.len()).sum();
    let set = Arc::new(FontSet { faces });
    let mut guard = cache().lock().unwrap_or_else(|e| e.into_inner());
    if guard.loaded.iter().any(|c| c.state.fingerprint == state.fingerprint && c.state.epoch == state.epoch) {
        return Some(set);
    }
    guard.loaded.push(CachedSet { state, set: set.clone(), bytes });
    while guard.loaded.len() > MAX_LOADED_SETS
        || guard.loaded.iter().map(|c| c.bytes).sum::<usize>() > MAX_FONT_BYTES
    {
        guard.loaded.remove(0);
    }
    Some(set)
}

fn discover(probes: &mut HashMap<PathBuf, Probe>) -> Vec<FaceStamp> {
    let dirs = font_dirs();
    let mut faces = Vec::new();
    if let Some(face) = read_first(&dirs, probes, SANS_FONTS) {
        faces.push(face);
    }
    for name in UI_SANS_FONTS {
        if let Some(face) = read_named(&dirs, probes, name) {
            faces.push(face);
        }
    }
    if let Some(face) = read_first(&dirs, probes, MONO_FONTS) {
        faces.push(face);
        if let Some(bold) = read_first(&dirs, probes, MONO_BOLD_FONTS) {
            faces.push(bold);
        }
    }
    faces
}

fn read_first(dirs: &[PathBuf], probes: &mut HashMap<PathBuf, Probe>, names: &[&str]) -> Option<FaceStamp> {
    for dir in dirs {
        for name in names {
            if let Some(face) = probe_path(probes, dir.join(name)) {
                return Some(face);
            }
        }
    }
    None
}

fn read_named(dirs: &[PathBuf], probes: &mut HashMap<PathBuf, Probe>, name: &str) -> Option<FaceStamp> {
    for dir in dirs {
        if let Some(face) = probe_path(probes, dir.join(name)) {
            return Some(face);
        }
    }
    None
}

fn probe_path(probes: &mut HashMap<PathBuf, Probe>, path: PathBuf) -> Option<FaceStamp> {
    if probes.len() > 128 {
        probes.clear();
    }
    let meta = std::fs::metadata(&path).ok()?;
    if !meta.is_file() {
        probes.remove(&path);
        return None;
    }
    let len = meta.len();
    let modified = meta.modified().ok().and_then(|t| t.duration_since(UNIX_EPOCH).ok()).map(|d| d.as_nanos());
    if let Some(probe) = probes.get(&path)
        && probe.len == len
        && probe.modified == modified
    {
        return probe.valid.then(|| FaceStamp { path, len, modified });
    }
    let valid = std::fs::File::open(&path)
        .ok()
        .and_then(|mut f| {
            let mut header = [0u8; 4];
            f.read_exact(&mut header).ok().map(|_| header)
        })
        .is_some_and(|header| is_sfnt(&header));
    probes.insert(path.clone(), Probe { len, modified, valid });
    valid.then_some(FaceStamp { path, len, modified })
}

fn fingerprint_of(faces: &[FaceStamp]) -> [u8; 32] {
    let mut hash = Sha256::new();
    hash.update(b"opencode-svg-fonts-v1\0");
    for face in faces {
        hash.update(face.path.as_os_str().as_encoded_bytes());
        hash.update(&[0]);
        hash.update(&face.len.to_le_bytes());
        match face.modified {
            Some(nanos) => {
                hash.update(&[1]);
                hash.update(&nanos.to_le_bytes());
            }
            None => hash.update(&[0]),
        }
    }
    hash.finalize().into()
}

pub(super) fn retained_bytes() -> usize {
    let guard = cache().lock().unwrap_or_else(|e| e.into_inner());
    let mut seen = HashSet::new();
    guard
        .loaded
        .iter()
        .flat_map(|c| c.set.faces.iter())
        .filter(|face| seen.insert(Arc::as_ptr(face).cast::<()>().addr()))
        .map(|face| face.len())
        .sum()
}

pub(super) fn metadata_bytes() -> usize {
    let guard = cache().lock().unwrap_or_else(|e| e.into_inner());
    let probes = guard
        .probes
        .capacity()
        .saturating_mul(std::mem::size_of::<PathBuf>() + std::mem::size_of::<Probe>() + 1)
        .saturating_add(guard.probes.keys().map(|p| p.as_os_str().len()).sum::<usize>());
    let loaded = guard
        .loaded
        .capacity()
        .saturating_mul(std::mem::size_of::<CachedSet>())
        .saturating_add(
            guard
                .loaded
                .iter()
                .map(|c| c.set.faces.capacity().saturating_mul(std::mem::size_of::<Arc<[u8]>>()))
                .sum::<usize>(),
        );
    let current = guard
        .current
        .as_ref()
        .map_or(0, |(_, paths)| paths.capacity().saturating_mul(std::mem::size_of::<PathBuf>()));
    probes.saturating_add(loaded).saturating_add(current)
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
