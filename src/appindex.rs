//! The application index: every launchable app with its icon, built out of
//! process and kept on disk.
//!
//! Listing the apps is [`crate::apps`], and costs more than the launcher
//! should pay. On Windows, enumerating the shell's AppsFolder and extracting
//! icons drags some forty DLLs into whichever process does it -
//! `windows.storage`, the state repository, the imaging stack - and they
//! never unload. Measured in a bare process: 1.7 MB private before, 5.5 MB
//! after enumerating names alone, 7.6 MB once icons are extracted too. On
//! Linux it is hundreds of small files to read, and an SVG library. So the
//! launcher never does either. A helper - this same exe run with
//! [`HELPER_FLAG`] - does the work, writes the result to [`path`], and exits;
//! the launcher reads the file, which touches no new library - and of that
//! only the names: an icon stays on disk until a row that has it is drawn.
//!
//! On every start the launcher loads the previous index immediately, so the
//! first summon already has everything, and runs the helper in the
//! background to pick up installs and removals. So does each summon after
//! one ([`is_stale`]), and `Apex: Reload`.
//! The file lives beside the launch history: machine-local, rebuilt on
//! demand, safe to delete.

use std::ffi::OsStr;
use std::fs::File;
use std::io::Read;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::Arc;
use std::time::{Duration, Instant};

use crate::apps;
use crate::icon;
use crate::plugin::{Icon, Stock};

/// Command-line flag that turns the exe into the index helper.
pub const HELPER_FLAG: &str = "--index";

/// How long the launcher waits for the helper before giving up on it.
/// Indexing takes about a second; this only matters if the shell hangs.
const HELPER_TIMEOUT: Duration = Duration::from_secs(60);

const MAGIC: &[u8; 8] = b"APEXIDX2";
/// "No icon" marker in the file.
const NO_BLOB: u32 = u32::MAX;
/// Sanity limits so a corrupt file cannot ask for absurd allocations.
const MAX_ICON_SIDE: u16 = 256;
const MAX_ENTRIES: u32 = 100_000;
const MAX_TABLE: u32 = 64 << 20;

/// One launchable application.
pub struct IndexedApp {
    /// Display name as shown in the Start menu, or the file stem for a
    /// source-folder entry.
    pub name: Arc<str>,
    /// What [`crate::apps`] launches it by: on Windows its AppsFolder
    /// parsing name, on Linux the id of its `.desktop` file - or, for either,
    /// the full path of a source-folder file.
    pub app_id: Arc<str>,
    pub icon: Option<Arc<Icon>>,
}

#[derive(Default)]
pub struct AppIndex {
    pub apps: Vec<IndexedApp>,
    /// The generic application icon, for entries without their own.
    pub fallback: Option<Arc<Icon>>,
    /// The folder icon, for the source-folder listing.
    pub folder: Option<Arc<Icon>>,
}

pub fn path() -> Option<PathBuf> {
    Some(crate::config::state_dir()?.join("index.bin"))
}

/// The index as last written by the helper, if there is one and it parses.
pub fn load() -> Option<AppIndex> {
    let started = Instant::now();
    let index = read(&path()?);
    crate::dlog!(
        "index: loaded {} apps in {:.1?}",
        index.as_ref().map_or(0, |i| i.apps.len()),
        started.elapsed()
    );
    index
}

/// Whether apps have come or gone since the index was written, by when the
/// folders they are in last changed. For a background thread: one of those
/// may be on a drive that is slow to answer.
pub fn is_stale() -> bool {
    let changed = |path: &Path| std::fs::metadata(path).and_then(|m| m.modified()).ok();
    let Some(written) = path().and_then(|path| changed(&path)) else {
        return true;
    };
    let sources = crate::config::Config::load().list_values(crate::config::SOURCES);
    let sources = sources.iter().map(|s| crate::config::source_dir(s).into());
    let mut folders = apps::folders().into_iter().chain(sources);
    folders.any(|folder: PathBuf| changed(&folder).is_some_and(|at| at > written))
}

/// Read the index at `path`, all but its icons.
pub fn read(path: &Path) -> Option<AppIndex> {
    let mut file = File::open(path).ok()?;
    let mut head = [0; HEAD];
    file.read_exact(&mut head).ok()?;
    let (magic, length) = head.split_at(MAGIC.len());
    let length = u32::from_le_bytes(length.try_into().ok()?);
    if magic != MAGIC || length > MAX_TABLE {
        return None;
    }
    let mut table = vec![0; length as usize];
    file.read_exact(&mut table).ok()?;
    let size = file.metadata().ok()?.len();
    decode(&table, Arc::new(file), size)
}

/// Entry point for `apex --index`: build the index and write it.
///
/// Runs before anything else in `main` - no config, no single-instance
/// check, no window - so a helper never interferes with the launcher.
pub fn helper_main() {
    let started = Instant::now();
    let sources = crate::config::Config::load().list_values(crate::config::SOURCES);
    let index = build(&sources);
    match save(&index) {
        Ok(()) => crate::dlog!(
            "index helper: wrote {} apps in {:.1?}",
            index.apps.len(),
            started.elapsed()
        ),
        Err(e) => crate::dlog!("index helper: write failed: {e}"),
    }
}

/// `program`, to be run out of sight and with no input.
pub fn unseen(program: impl AsRef<OsStr>) -> Command {
    let mut command = Command::new(program);
    command.stdin(Stdio::null());
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        /// CREATE_NO_WINDOW: a console flashing up at every start would be
        /// absurd.
        const CREATE_NO_WINDOW: u32 = 0x0800_0000;
        command.creation_flags(CREATE_NO_WINDOW);
    }
    command
}

/// Run this same program with `args`, and wait for it. Returns whether it
/// finished cleanly.
pub fn run_helper(args: impl IntoIterator<Item = String>, out: Stdio) -> bool {
    // The program that is running, even once an update has replaced its file.
    #[cfg(target_os = "linux")]
    let exe = PathBuf::from("/proc/self/exe");
    #[cfg(not(target_os = "linux"))]
    let Ok(exe) = std::env::current_exe() else {
        return false;
    };
    let child = unseen(&exe)
        .args(args)
        .stdout(out)
        .stderr(Stdio::null())
        .spawn();
    let mut child = match child {
        Ok(c) => c,
        Err(e) => {
            crate::dlog!("index: could not start helper {}: {e}", exe.display());
            return false;
        }
    };
    let started = Instant::now();
    loop {
        match child.try_wait() {
            Ok(Some(status)) => return status.success(),
            Ok(None) if started.elapsed() < HELPER_TIMEOUT => {
                std::thread::sleep(Duration::from_millis(25));
            }
            Ok(None) => {
                crate::dlog!("index: helper timed out, killing it");
                let _ = child.kill();
                return false;
            }
            Err(_) => return false,
        }
    }
}

// ---- building (helper process) ------------------------------------------

/// Enumerate and extract everything. This is the expensive part, and the
/// reason the helper exists; the launcher only calls it as a last resort when
/// the helper cannot be run at all.
pub fn build(sources: &[String]) -> AppIndex {
    let mut apps = apps::list();
    for dir in sources {
        scan_source(&crate::config::source_dir(dir), &mut apps);
    }
    apps.sort_by_cached_key(|a| (a.name.to_lowercase(), a.name.clone()));
    apps.dedup_by(|a, b| a.name == b.name && a.app_id == b.app_id);
    // Shared by every entry that has no icon of its own, so the fallback
    // costs one bitmap rather than one per app.
    let fallback = icon::stock(Stock::Application).map(Arc::new);
    for app in apps.iter_mut().filter(|a| a.icon.is_none()) {
        app.icon = fallback.clone();
    }
    AppIndex {
        apps,
        fallback,
        folder: icon::stock(Stock::Folder).map(Arc::new),
    }
}

/// Index launchable files sitting directly in a user-added source folder.
///
/// One level only, deliberately: a source pointed at a deep tree - or at a
/// drive root by mistake - would otherwise stall indexing.
fn scan_source(dir: &str, out: &mut Vec<IndexedApp>) {
    let Ok(listing) = std::fs::read_dir(dir) else {
        crate::dlog!("index: source unreadable, skipping: {dir}");
        return;
    };
    let mut found = 0usize;
    for entry in listing.flatten() {
        let path = entry.path();
        if !path.is_file() || !apps::is_launchable(&path) {
            continue;
        }
        let (Some(name), Some(full)) = (path.file_stem().and_then(|s| s.to_str()), path.to_str())
        else {
            continue;
        };
        out.push(IndexedApp {
            name: name.into(),
            app_id: full.into(),
            icon: icon::from_path(full).map(Arc::new),
        });
        found += 1;
    }
    crate::dlog!("index: source {dir} contributed {found} entries");
}

// ---- file format ----------------------------------------------------------
//
// Little-endian throughout:
//
//   "APEXIDX2"
//   u32 length of the table, which is all the launcher reads:
//     u32 bitmap count, then per bitmap: u16 width, u16 height
//     u32 fallback bitmap, u32 folder bitmap     (NO_BLOB when absent)
//     u32 app count, then per app: u16 len + name, u16 len + app id, u32 bitmap
//   the bitmaps: width*height*4 BGRA each, one after the other
//
// Bitmaps are stored once and referenced by index: many apps share the
// generic icon, and several Store apps share one image, so this keeps the
// file at a couple of megabytes rather than ten.

/// What comes before the table.
const HEAD: usize = MAGIC.len() + 4;

fn save(index: &AppIndex) -> std::io::Result<()> {
    let path = path().ok_or(std::io::ErrorKind::NotFound)?;
    crate::config::write_file(&path, &encode(index))
}

pub fn encode(index: &AppIndex) -> Vec<u8> {
    let mut blobs: Vec<Arc<Icon>> = Vec::new();
    // Dedup by pointer first (shared Arcs), then by content, since the same
    // image extracted twice is two allocations with identical pixels.
    let mut by_ptr: Vec<(*const Icon, u32)> = Vec::new();
    let mut by_hash: Vec<(u64, u32)> = Vec::new();
    let mut blob_of = |icon: &Option<Arc<Icon>>| -> u32 {
        let Some(icon) = icon else { return NO_BLOB };
        let ptr = Arc::as_ptr(icon);
        if let Some((_, i)) = by_ptr.iter().find(|(p, _)| *p == ptr) {
            return *i;
        }
        let hash = fnv1a(icon);
        if let Some((_, i)) = by_hash
            .iter()
            .find(|(h, i)| *h == hash && same_pixels(&blobs[*i as usize], icon))
        {
            by_ptr.push((ptr, *i));
            return *i;
        }
        let i = blobs.len() as u32;
        blobs.push(icon.clone());
        by_ptr.push((ptr, i));
        by_hash.push((hash, i));
        i
    };

    let app_blobs: Vec<u32> = index.apps.iter().map(|a| blob_of(&a.icon)).collect();
    let fallback = blob_of(&index.fallback);
    let folder = blob_of(&index.folder);

    let mut out = MAGIC.to_vec();
    put_u32(&mut out, 0); // the length, below
    put_u32(&mut out, blobs.len() as u32);
    for b in &blobs {
        put_u16(&mut out, b.width as u16);
        put_u16(&mut out, b.height as u16);
    }
    put_u32(&mut out, fallback);
    put_u32(&mut out, folder);
    put_u32(&mut out, index.apps.len() as u32);
    for (app, blob) in index.apps.iter().zip(app_blobs) {
        put_str(&mut out, &app.name);
        put_str(&mut out, &app.app_id);
        put_u32(&mut out, blob);
    }
    let length = (out.len() - HEAD) as u32;
    out[MAGIC.len()..HEAD].copy_from_slice(&length.to_le_bytes());
    for b in &blobs {
        out.extend_from_slice(&b.bgra());
    }
    out
}

/// Parse the table of a file written by [`encode`], `size` bytes long in
/// all. Anything malformed - truncated, an out-of-range reference - yields
/// `None`, never a panic: the launcher then just runs the helper again.
fn decode(table: &[u8], file: Arc<File>, size: u64) -> Option<AppIndex> {
    let mut r = Reader {
        bytes: table,
        pos: 0,
    };
    let blob_count = r.u32()?;
    if blob_count > MAX_ENTRIES {
        return None;
    }
    let mut at = (HEAD + table.len()) as u64;
    let mut blobs: Vec<Arc<Icon>> = Vec::new();
    for _ in 0..blob_count {
        let width = r.u16()?;
        let height = r.u16()?;
        if width == 0 || height == 0 || width > MAX_ICON_SIDE || height > MAX_ICON_SIDE {
            return None;
        }
        let (width, height) = (width as u32, height as u32);
        blobs.push(Arc::new(Icon::stored(width, height, file.clone(), at)));
        at += (width * height * 4) as u64;
    }
    if at != size {
        return None;
    }
    let blob = |i: u32| -> Option<Option<Arc<Icon>>> {
        if i == NO_BLOB {
            Some(None)
        } else {
            blobs.get(i as usize).cloned().map(Some)
        }
    };
    let fallback = blob(r.u32()?)?;
    let folder = blob(r.u32()?)?;
    let app_count = r.u32()?;
    if app_count > MAX_ENTRIES {
        return None;
    }
    let mut apps = Vec::new();
    for _ in 0..app_count {
        let name = r.str()?;
        let app_id = r.str()?;
        let icon = blob(r.u32()?)?;
        apps.push(IndexedApp { name, app_id, icon });
    }
    Some(AppIndex {
        apps,
        fallback,
        folder,
    })
}

struct Reader<'a> {
    bytes: &'a [u8],
    pos: usize,
}

impl<'a> Reader<'a> {
    fn take(&mut self, n: usize) -> Option<&'a [u8]> {
        let slice = self.bytes.get(self.pos..self.pos.checked_add(n)?)?;
        self.pos += n;
        Some(slice)
    }
    fn u16(&mut self) -> Option<u16> {
        self.take(2).map(|b| u16::from_le_bytes([b[0], b[1]]))
    }
    fn u32(&mut self) -> Option<u32> {
        self.take(4)
            .map(|b| u32::from_le_bytes([b[0], b[1], b[2], b[3]]))
    }
    fn str(&mut self) -> Option<Arc<str>> {
        let len = self.u16()? as usize;
        std::str::from_utf8(self.take(len)?).ok().map(Arc::from)
    }
}

fn put_u16(out: &mut Vec<u8>, v: u16) {
    out.extend_from_slice(&v.to_le_bytes());
}

fn put_u32(out: &mut Vec<u8>, v: u32) {
    out.extend_from_slice(&v.to_le_bytes());
}

/// Length-prefixed UTF-8, truncated at a char boundary if it would not fit
/// the u16 prefix - names and ids are a few dozen bytes in practice.
fn put_str(out: &mut Vec<u8>, s: &str) {
    let mut end = s.len().min(u16::MAX as usize);
    while !s.is_char_boundary(end) {
        end -= 1;
    }
    put_u16(out, end as u16);
    out.extend_from_slice(&s.as_bytes()[..end]);
}

fn fnv1a(icon: &Icon) -> u64 {
    let mut h: u64 = 0xcbf2_9ce4_8422_2325;
    for b in icon
        .width
        .to_le_bytes()
        .iter()
        .chain(icon.height.to_le_bytes().iter())
        .chain(icon.bgra().iter())
    {
        h ^= *b as u64;
        h = h.wrapping_mul(0x0000_0100_0000_01b3);
    }
    h
}

fn same_pixels(a: &Icon, b: &Icon) -> bool {
    a.width == b.width && a.height == b.height && a.bgra() == b.bgra()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn icon(fill: u8) -> Arc<Icon> {
        Arc::new(Icon::new(2, 2, vec![fill; 16]))
    }

    fn app(name: &str, icon: Option<Arc<Icon>>) -> IndexedApp {
        IndexedApp {
            name: name.into(),
            app_id: format!("id-{name}").into(),
            icon,
        }
    }

    /// What reading a file of these bytes gives.
    fn read_bytes(test: &str, bytes: &[u8]) -> Option<AppIndex> {
        let dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("target/index-test");
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join(test);
        std::fs::write(&path, bytes).unwrap();
        read(&path)
    }

    #[test]
    fn round_trips_and_shares_identical_bitmaps() {
        let shared = icon(7);
        let index = AppIndex {
            apps: vec![
                app("Alpha", Some(shared.clone())),
                app("Beta", Some(shared.clone())),
                // Same pixels, different allocation: still one blob.
                app("Gamma", Some(icon(7))),
                app("Delta", Some(icon(9))),
                app("Epsilon", None),
            ],
            fallback: Some(shared),
            folder: None,
        };
        let bytes = encode(&index);
        assert_eq!(bytes[HEAD..HEAD + 4], 2u32.to_le_bytes());

        let back = read_bytes("round-trip", &bytes).expect("decodes");
        assert_eq!(back.apps.len(), 5);
        assert_eq!(&*back.apps[0].name, "Alpha");
        assert_eq!(&*back.apps[0].app_id, "id-Alpha");
        assert_eq!(*back.apps[0].icon.as_ref().unwrap().bgra(), [7; 16]);
        assert_eq!(*back.apps[3].icon.as_ref().unwrap().bgra(), [9; 16]);
        assert!(back.apps[4].icon.is_none());
        assert!(back.folder.is_none());
        // Shared on the way in, shared on the way out.
        assert!(Arc::ptr_eq(
            back.apps[0].icon.as_ref().unwrap(),
            back.apps[2].icon.as_ref().unwrap()
        ));
        assert!(Arc::ptr_eq(
            back.fallback.as_ref().unwrap(),
            back.apps[1].icon.as_ref().unwrap()
        ));
    }

    #[test]
    fn a_new_index_takes_the_place_of_one_whose_icons_are_in_use() {
        let path = crate::config::state_dir().unwrap().join("in-use.bin");
        let write = |fill| {
            let index = AppIndex {
                apps: vec![app("Alpha", Some(icon(fill)))],
                ..Default::default()
            };
            crate::config::write_file(&path, &encode(&index)).expect("written");
            read(&path).expect("read").apps.remove(0).icon.unwrap()
        };
        let old = write(1);
        let new = write(2);
        assert_eq!(*new.bgra(), [2; 16]);
        assert_eq!(*old.bgra(), [1; 16]);
    }

    #[test]
    fn empty_index_round_trips() {
        let back = read_bytes("empty", &encode(&AppIndex::default())).expect("decodes");
        assert!(back.apps.is_empty());
        assert!(back.fallback.is_none());
    }

    #[test]
    fn unicode_names_survive() {
        let index = AppIndex {
            apps: vec![app("Café ☕ 日本語", None)],
            ..Default::default()
        };
        let back = read_bytes("unicode", &encode(&index)).unwrap();
        assert_eq!(&*back.apps[0].name, "Café ☕ 日本語");
    }

    #[test]
    fn corrupt_files_are_rejected_not_panicked() {
        let index = AppIndex {
            apps: vec![app("Alpha", Some(icon(1)))],
            fallback: Some(icon(2)),
            folder: None,
        };
        let bytes = encode(&index);
        let read = |bytes: &[u8]| read_bytes("corrupt", bytes);
        assert!(read(&bytes).is_some());
        // Every truncation point must fail cleanly.
        for cut in 0..bytes.len() {
            assert!(read(&bytes[..cut]).is_none(), "cut at {cut} decoded");
        }
        let edited = |at: usize, new: &[u8]| {
            let mut bytes = bytes.clone();
            bytes[at..at + new.len()].copy_from_slice(new);
            bytes
        };
        assert!(read(&edited(7, b"9")).is_none(), "another version");
        // The app's reference to a bitmap, last in the table, past the end.
        let table = bytes.len() - 2 * 16;
        assert!(read(&edited(table - 4, &5u32.to_le_bytes())).is_none());
        // Absurd sizes, which must not be allocated for.
        assert!(read(&edited(HEAD + 4, &u16::MAX.to_le_bytes())).is_none());
        assert!(read(&edited(MAGIC.len(), &u32::MAX.to_le_bytes())).is_none());
    }
}
