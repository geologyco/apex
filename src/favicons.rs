//! The icons of the websites that quicklinks lead to, as a browser has them on
//! its tabs.
//!
//! This is the one thing apex uses the network for, and it asks nobody but the
//! website itself: for the page, without what a search puts in the link, and
//! for the icon that page names. `[general] website_icons = false` turns it
//! off.
//!
//! Each is fetched once, by a helper like that of [`crate::appindex`]: this
//! same program, run with [`HELPER_FLAG`] and the pages. It has `curl` fetch
//! them, draws what that brings, writes it to its output and ends. They are
//! kept in a file like the index of apps, by page, and here too an icon is
//! only read once a row that has it is drawn.

use std::collections::HashMap;
use std::fs::File;
use std::io::Write;
use std::path::PathBuf;
use std::sync::Arc;
use std::sync::mpsc::{Receiver, channel};
use std::time::{Duration, Instant};

use crate::appindex::{self, AppIndex, IndexedApp};
use crate::config;
use crate::plugin::Icon;

/// Command-line flag that turns the exe into the helper.
pub const HELPER_FLAG: &str = "--favicons";

/// How long a page that could not be reached is left alone.
const RETRY: Duration = Duration::from_secs(600);

/// How many pages are asked for at once.
const AT_ONCE: usize = 8;

/// How many of the icons a page names are tried.
const TRIES: usize = 4;

/// The least that is not blurry at the size icons are drawn at, in pixels.
const SHARP: u32 = 48;

/// The page a link leads to, without what a search or an argument puts in it.
/// `None` for a link that is to no website, or that has a password in it.
fn page(link: &str) -> Option<&str> {
    let end = link.find(['?', '#', '{']).unwrap_or(link.len());
    let (page, rest) = link.split_at(end);
    let (_, address) = page
        .split_once("://")
        .filter(|(scheme, _)| matches!(*scheme, "http" | "https"))?;
    let whole = address.contains('/') || !rest.starts_with('{');
    (whole && !address.is_empty() && !address.contains('@')).then_some(page)
}

/// The icons that were fetched, for the launcher.
pub struct Favicons {
    /// By page. One without an icon was asked for and has none.
    known: Vec<IndexedApp>,
    /// When a page was last asked for.
    asked: HashMap<String, Instant>,
    pending: Option<Receiver<Vec<IndexedApp>>>,
}

fn path() -> Option<PathBuf> {
    Some(config::state_dir()?.join("favicons.bin"))
}

/// Those that are kept on disk.
fn kept() -> Vec<IndexedApp> {
    let index = path().and_then(|path| appindex::read(&path));
    index.map_or(Vec::new(), |index| index.apps)
}

impl Favicons {
    pub fn load() -> Self {
        Self {
            known: kept(),
            asked: HashMap::new(),
            pending: None,
        }
    }

    /// The icon of the page a link leads to, if it is there.
    pub fn get(&self, link: &str) -> Option<Arc<Icon>> {
        let page = page(link)?;
        self.known.iter().find(|k| *k.name == *page)?.icon.clone()
    }

    /// Have the icons for `links` fetched that are not there yet, or with
    /// `again` all of them, in the background.
    pub fn fetch<'a>(&mut self, links: impl Iterator<Item = &'a str>, again: bool) {
        let pages: Vec<String> = links.filter_map(page).map(str::to_string).collect();
        let lately = |page: &String| self.asked.get(page).is_some_and(|at| at.elapsed() < RETRY);
        let known = |page: &String| self.known.iter().any(|k| *k.name == **page);
        let mut wanted = pages.clone();
        wanted.retain(|page| again || !(known(page) || lately(page)));
        wanted.sort();
        wanted.dedup();
        // The tests leave websites alone.
        if wanted.is_empty() || self.pending.is_some() || cfg!(test) {
            return;
        }
        let now = Instant::now();
        self.asked.extend(wanted.iter().map(|p| (p.clone(), now)));
        let (tx, rx) = channel();
        crate::platform::aside(move || {
            if let Some(all) = update(&pages, wanted) {
                // Ignored if the plugin is gone.
                let _ = tx.send(all);
                crate::window::list_changed();
            }
        });
        self.pending = Some(rx);
    }

    /// Take in what was fetched. True if that is something new.
    pub fn poll(&mut self) -> bool {
        use std::sync::mpsc::TryRecvError;
        match self.pending.as_ref().map(Receiver::try_recv) {
            None | Some(Err(TryRecvError::Empty)) => false,
            Some(news) => {
                self.pending = None;
                news.map(|known| self.known = known).is_ok()
            }
        }
    }
}

/// Have the helper fetch the icons of `wanted`, and keep them beside those of
/// the other `pages`. A page it could not reach keeps the one it had.
fn update(pages: &[String], wanted: Vec<String>) -> Option<Vec<IndexedApp>> {
    let path = path()?;
    let new = path.with_extension("new");
    std::fs::create_dir_all(path.parent()?).ok()?;
    let out = File::create(&new).ok()?;
    let args = std::iter::once(HELPER_FLAG.to_string()).chain(wanted);
    let done = appindex::run_helper(args, out.into());
    let index = appindex::read(&new).filter(|_| done);
    let mut all = index.map_or(Vec::new(), |index| index.apps);
    let mut old = kept();
    old.retain(|o| pages.iter().any(|p| **p == *o.name) && !all.iter().any(|n| n.name == o.name));
    all.append(&mut old);
    let index = AppIndex {
        apps: all,
        ..Default::default()
    };
    let written = config::write_file(&path, &appindex::encode(&index));
    let _ = std::fs::remove_file(&new);
    written.ok().map(|()| kept())
}

// ---- fetching (helper process) --------------------------------------------

/// Entry point for `apex --favicons <page>...`: fetch the icon of each, and
/// write them to the output as an index.
pub fn helper_main(pages: &[String]) {
    // Whatever a website sends is about to be read.
    #[cfg(windows)]
    crate::launch::drop_rights();
    let mut apps = Vec::new();
    for some in pages.chunks(AT_ONCE) {
        std::thread::scope(|scope| {
            let icons: Vec<_> = some.iter().map(|p| scope.spawn(|| icon_of(p))).collect();
            for (page, icon) in some.iter().zip(icons) {
                // One that was not reached is left out, to be asked again.
                if let Ok(Some(icon)) = icon.join() {
                    apps.push(IndexedApp {
                        name: page.as_str().into(),
                        app_id: "".into(),
                        icon: icon.map(Arc::new),
                    });
                }
            }
        });
    }
    let index = AppIndex {
        apps,
        ..Default::default()
    };
    if let Err(e) = std::io::stdout().write_all(&appindex::encode(&index)) {
        crate::dlog!("favicons: {e}");
    }
}

/// The icon of a page: nothing when it could not be reached, and `Some(None)`
/// when it has none.
fn icon_of(page: &str) -> Option<Option<Icon>> {
    let (html, end) = curl(page, &[])?;
    let named = named_icons(&String::from_utf8_lossy(&html));
    let mut urls: Vec<String> = named
        .iter()
        .take(TRIES)
        .map(|href| resolve(&end, href))
        .collect();
    let own = resolve(page, "/favicon.ico");
    if host(page) == host(&end) {
        urls.push(own);
    } else {
        // Mostly a page to sign in at, which many websites may share.
        urls.insert(0, own);
        urls.push(resolve(&end, "/favicon.ico"));
    }
    let icon = urls.iter().find_map(|url| {
        let (bytes, _) = curl(url, &["--fail"])?;
        // Some have an empty one, to be spared the question.
        crate::icon::decode(&bytes).filter(|icon| icon.bgra().iter().any(|b| *b > 0))
    });
    Some(icon.map(finished))
}

/// What is at `url`, and where that turned out to be.
fn curl(url: &str, options: &[&str]) -> Option<(Vec<u8>, String)> {
    #[cfg(windows)]
    let program = crate::script::system32("curl.exe");
    #[cfg(not(windows))]
    let program = "curl";
    let out = appindex::unseen(program)
        .args(["--silent", "--location", "--max-redirs", "5"])
        .args(["--proto", "=http,https"])
        .args(["--max-time", "10", "--max-filesize", "4000000"])
        .args(["--user-agent", "Mozilla/5.0 (compatible; Apex)"])
        .args(["--write-out", "%{stderr}%{url_effective}"])
        .args(options)
        .args(["--url", url])
        .output()
        .inspect_err(|e| crate::dlog!("favicons: no curl: {e}"))
        .ok()?;
    let end = String::from_utf8_lossy(&out.stderr).into_owned();
    out.status.success().then_some((out.stdout, end))
}

/// The host of an address, by which two are the same website.
fn host(url: &str) -> &str {
    let address = url.split_once("://").map_or(url, |(_, address)| address);
    let host = address.split(['/', '?', '#']).next().unwrap_or(address);
    host.strip_prefix("www.").unwrap_or(host)
}

/// Where a reference on the page at `base` leads.
fn resolve(base: &str, href: &str) -> String {
    let base = base.split(['?', '#']).next().unwrap_or(base);
    let address = base.find("://").map_or(0, |i| i + 3);
    let path = base[address..]
        .find('/')
        .map_or(base.len(), |i| address + i);
    if href.starts_with("http://") || href.starts_with("https://") {
        href.to_string()
    } else if href.starts_with("//") {
        format!("{}{href}", &base[..address.saturating_sub(2)])
    } else if href.starts_with('/') {
        format!("{}{href}", &base[..path])
    } else {
        let folder = base[path..]
            .rfind('/')
            .map_or("", |i| &base[path..path + i]);
        format!("{}{folder}/{href}", &base[..path])
    }
}

/// The icons a page names, the best first: a drawing, then the smallest that
/// is large enough, then the largest of the rest.
fn named_icons(html: &str) -> Vec<String> {
    let mut icons: Vec<(u32, String)> = html
        .split('<')
        .filter_map(|tag| tag.split_at_checked(4))
        .filter(|(name, _)| name.eq_ignore_ascii_case("link"))
        .filter_map(|(_, tag)| {
            let get = |name| attribute(tag.split('>').next()?, name);
            let rel = get("rel")?.to_ascii_lowercase();
            // Large, and drawn to the edges for a phone to round.
            let touch = rel.contains("apple-touch-icon");
            if !touch && !rel.split_ascii_whitespace().any(|r| r == "icon") {
                return None;
            }
            let href = get("href").filter(|h| !h.is_empty() && !h.starts_with("data:"))?;
            let drawing = get("type").is_some_and(|t| t.contains("svg")) || href.ends_with(".svg");
            let sizes = get("sizes").unwrap_or_default();
            let side = sizes
                .split_ascii_whitespace()
                .filter_map(|size| size.split(['x', 'X']).next()?.parse().ok())
                .max()
                .unwrap_or(if touch { 180 } else { 32 });
            let rank = match side {
                _ if drawing => 0,
                SHARP.. => side,
                _ => u32::MAX - side,
            };
            Some((rank, href))
        })
        .collect();
    icons.sort_by_key(|(rank, _)| *rank);
    icons.into_iter().map(|(_, href)| href).collect()
}

/// An attribute of a tag, given what follows the tag's name.
fn attribute(tag: &str, name: &str) -> Option<String> {
    let blank = |c: char| c.is_ascii_whitespace() || c == '/';
    let mut rest = tag.trim_start_matches(blank);
    while !rest.is_empty() {
        let end = rest.find(|c| blank(c) || c == '=').unwrap_or(rest.len());
        let (this, after) = rest.split_at(end);
        let mut value = "";
        rest = after.trim_ascii_start();
        if let Some(after) = rest.strip_prefix('=') {
            let after = after.trim_ascii_start();
            (value, rest) = match after.chars().next() {
                Some(quote @ ('"' | '\'')) => {
                    let after = &after[1..];
                    after.split_once(quote).unwrap_or((after, ""))
                }
                _ => after.split_at(
                    after
                        .find(|c: char| c.is_ascii_whitespace())
                        .unwrap_or(after.len()),
                ),
            };
        }
        if this.eq_ignore_ascii_case(name) {
            return Some(value.trim().replace("&amp;", "&"));
        }
        rest = rest.trim_start_matches(blank);
    }
    None
}

/// An icon as it is to be among those of apps: with round corners when it
/// fills its square, and on a light plate when it is all dark, as one made
/// for a light tab may be.
fn finished(icon: Icon) -> Icon {
    let side = icon.width as usize;
    let mut bgra = icon.bgra().into_owned();
    // Not at the very edge, where one that was enlarged has faded.
    let (near, far) = (side / 16, side - 1 - side / 16);
    let corners = [(near, near), (far, near), (near, far), (far, far)];
    let fills = corners
        .iter()
        .all(|(x, y)| bgra[(y * side + x) * 4 + 3] > 240);
    let seen = bgra.as_chunks::<4>().0.iter().filter(|p| p[3] > 128);
    let light = |p: &&[u8; 4]| p[..3].iter().any(|c| *c > 96);
    let dark = seen.clone().filter(light).count() * 20 < seen.count();
    if !fills && !dark {
        return icon;
    }
    if !fills {
        bgra = shrunk(&bgra, side);
    }
    for (i, pixel) in bgra.as_chunks_mut::<4>().0.iter_mut().enumerate() {
        let inside = within(i % side, i / side, side);
        let alpha = pixel[3] as f32 / 255.0;
        for c in pixel {
            let c_ = *c as f32;
            *c = if fills {
                c_ * inside
            } else {
                c_ + 245.0 * inside * (1.0 - alpha)
            } as u8;
        }
    }
    Icon::new(icon.width, icon.height, bgra)
}

/// How much of a pixel is in a square of `side` with round corners.
fn within(x: usize, y: usize, side: usize) -> f32 {
    let half = side as f32 / 2.0;
    let radius = side as f32 * 0.22;
    let past = |at: usize| ((at as f32 + 0.5 - half).abs() - half + radius).max(0.0);
    (radius - past(x).hypot(past(y)) + 0.5).clamp(0.0, 1.0)
}

/// The same picture with a margin around it.
fn shrunk(bgra: &[u8], side: usize) -> Vec<u8> {
    const SCALE: f32 = 0.72;
    let margin = side as f32 * (1.0 - SCALE) / 2.0;
    // Each pixel is the mean of a few points in it.
    const POINTS: usize = 4;
    let from = |at: usize, point: usize| {
        let at = at as f32 + (point as f32 + 0.5) / POINTS as f32;
        let from = (at - margin) / SCALE;
        (0.0..side as f32).contains(&from).then_some(from as usize)
    };
    let mut to = vec![0; bgra.len()];
    for (i, pixel) in to.as_chunks_mut::<4>().0.iter_mut().enumerate() {
        let mut sum = [0u32; 4];
        for point in 0..POINTS * POINTS {
            let x = from(i % side, point % POINTS);
            let y = from(i / side, point / POINTS);
            if let (Some(x), Some(y)) = (x, y) {
                let at = (y * side + x) * 4;
                for (sum, c) in sum.iter_mut().zip(&bgra[at..at + 4]) {
                    *sum += *c as u32;
                }
            }
        }
        *pixel = sum.map(|c| (c / (POINTS * POINTS) as u32) as u8);
    }
    to
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_link_leads_to_a_page_without_what_is_filled_in() {
        for (link, wanted) in [
            (
                "https://github.com/search?q={query}",
                Some("https://github.com/search"),
            ),
            (
                "https://claude.ai/new#settings",
                Some("https://claude.ai/new"),
            ),
            ("http://localhost:3000", Some("http://localhost:3000")),
            (
                r#"https://x.dev/{argument name="a"}/b"#,
                Some("https://x.dev/"),
            ),
            // Which host that is, only what is typed says.
            ("https://{env}.x.dev/", None),
            ("https://app-{env}.x.dev/", None),
            // Not to be sent, nor written down.
            ("https://me:secret@x.dev/", None),
            ("https://", None),
            ("slack://open", None),
            ("mailto:me@x.dev", None),
            ("~/scripts/x.sh", None),
        ] {
            assert_eq!(page(link), wanted, "{link}");
        }
    }

    #[test]
    fn the_best_of_the_icons_a_page_names_comes_first() {
        let html = r##"<html><head><LINK REL="Shortcut Icon" HREF=/favicon.ico>
            <link rel="stylesheet" href="/icon.css"><link rel=mask-icon href="/mask.svg">
            <link rel="icon" sizes="32x32" href='/32.png'/><link rel="fluid-icon" href="/f.png">
            <link rel="icon" sizes="192x192" href="/192.png">
            <link rel="icon" type="image/png" sizes="16x16 96x96" href="/96.png?a=1&amp;b=2">
            <link rel="apple-touch-icon" href="touch.png"><link rel="icon" href="data:image/png;base64,AA">
            <link href="//cdn.x.dev/drawn.svg" crossorigin rel="alternate icon">
            <link rel="icon">"##;
        assert_eq!(
            named_icons(html),
            [
                "//cdn.x.dev/drawn.svg",
                "/96.png?a=1&b=2",
                "touch.png",
                "/192.png",
                "/favicon.ico",
                "/32.png",
            ]
        );
        assert!(named_icons("<link rel='icon' href=\"/unclosed").len() < 2);
        assert!(named_icons("no < tags >, <lin, <link, <link =, <link = = '>").is_empty());
    }

    #[test]
    fn references_are_from_the_page_they_are_on() {
        let base = "https://x.dev/a/b?c=/d/";
        assert_eq!(resolve(base, "i.png"), "https://x.dev/a/i.png");
        assert_eq!(resolve(base, "/i.png"), "https://x.dev/i.png");
        assert_eq!(resolve(base, "//cdn.dev/i.png"), "https://cdn.dev/i.png");
        assert_eq!(resolve(base, "http://y.dev/i"), "http://y.dev/i");
        assert_eq!(resolve("https://x.dev", "i.png"), "https://x.dev/i.png");
        assert_eq!(resolve("https://x.dev?q", "/i"), "https://x.dev/i");
        assert_eq!(host("https://www.x.dev/a"), host("http://x.dev"));
        assert_ne!(host("https://mail.x.dev"), host("https://x.dev"));
    }

    fn filled(pixel: [u8; 4]) -> Icon {
        Icon::new(20, 20, pixel.repeat(400))
    }

    fn pixel(icon: &Icon, x: usize, y: usize) -> [u8; 4] {
        let at = (y * icon.width as usize + x) * 4;
        icon.bgra()[at..at + 4].try_into().unwrap()
    }

    #[test]
    fn a_full_square_gets_round_corners() {
        let icon = finished(filled([200, 100, 50, 255]));
        assert_eq!(pixel(&icon, 0, 0), [0; 4]);
        assert_eq!(pixel(&icon, 10, 0), [200, 100, 50, 255]);
        assert_eq!(pixel(&icon, 10, 10), [200, 100, 50, 255]);
    }

    #[test]
    fn a_dark_drawing_gets_a_light_plate_and_any_other_is_left_alone() {
        // A bar across the middle, on nothing.
        let bar = |colour: [u8; 4]| {
            let mut bgra = vec![0; 1600];
            bgra[8 * 80..12 * 80]
                .chunks_mut(4)
                .for_each(|p| p.copy_from_slice(&colour));
            Icon::new(20, 20, bgra)
        };
        let dark = finished(bar([30, 25, 20, 255]));
        assert_eq!(pixel(&dark, 10, 10), [30, 25, 20, 255]);
        assert_eq!(pixel(&dark, 10, 2), [245, 245, 245, 245]);
        assert_eq!(pixel(&dark, 0, 0)[3], 0);
        let blue = bar([200, 80, 0, 255]);
        let before = blue.bgra().into_owned();
        assert_eq!(*finished(blue).bgra(), before);
    }

    /// An `.ico` with one picture of 16 pixels a side, in this many bits to
    /// a pixel: blue above and red below, and clear in the bottom row.
    fn ico(bits: u8) -> Vec<u8> {
        let (blue, red) = ([255, 60, 20, 0], [20, 40, 230, 0]);
        let mut picture = Vec::new();
        for number in [40, 16, 32, 1 | (bits as u32) << 16, 0, 0, 0, 0, 0, 0] {
            picture.extend(number.to_le_bytes());
        }
        if bits == 4 {
            picture.extend([blue, red].concat());
            picture.resize(40 + 16 * 4, 0);
        }
        // From the bottom up.
        for y in 0..16 {
            let colour = if y < 8 { red } else { blue };
            picture.extend(match bits {
                4 => vec![if y < 8 { 0x11 } else { 0 }; 8],
                _ => colour[..bits as usize / 8].repeat(16),
            });
        }
        for y in 0..16 {
            picture.extend(if y == 0 { [255, 255, 0, 0] } else { [0; 4] });
        }
        let mut file = vec![0, 0, 1, 0, 1, 0, 16, 16, 0, 0, 1, 0, bits, 0];
        file.extend((picture.len() as u32).to_le_bytes());
        file.extend(22u32.to_le_bytes());
        file.extend(picture);
        file
    }

    #[test]
    fn icons_are_read_whatever_their_colours_are_kept_as() {
        for bits in [4, 24, 32] {
            let icon = crate::icon::decode(&ico(bits)).unwrap_or_else(|| panic!("{bits} bits"));
            let side = icon.width as usize;
            let near = |a: [u8; 4], b: [u8; 4]| a.iter().zip(b).all(|(a, b)| a.abs_diff(b) < 6);
            let (top, low) = (
                pixel(&icon, side / 2, side / 4),
                pixel(&icon, side / 2, side * 3 / 4),
            );
            assert!(near(top, [255, 60, 20, 255]), "{bits} bits: {top:?}");
            assert!(near(low, [20, 40, 230, 255]), "{bits} bits: {low:?}");
            assert!(pixel(&icon, side / 2, side - 1)[3] < 80, "{bits} bits");
        }
        // Cut short anywhere, it is no icon, and no more than that.
        let whole = ico(4);
        for end in 0..whole.len() {
            let _ = crate::icon::decode(&whole[..end]);
        }
    }

    #[test]
    fn this_system_reads_what_websites_have() {
        let ico = include_bytes!("../assets/apex.ico");
        // The one of 48 pixels in there is a PNG.
        for bytes in [&ico[..], &ico[4569..][..4073]] {
            let icon = crate::icon::decode(bytes).expect("an icon");
            assert_eq!(icon.width, icon.height);
            assert!(icon.width >= SHARP);
            // In the light blue of the A.
            let side = icon.width as usize;
            let [blue, _, red, alpha] = pixel(&icon, side / 2, side / 3);
            assert!(blue > 200 && red < 150 && alpha > 240);
        }
        for size in ["viewBox='0 0 8 8'", "width='8' height='8'"] {
            let svg = format!(
                "<svg xmlns='http://www.w3.org/2000/svg' {size}>
                <path fill='#1a64ff' d='M0 0h8v4H0z'/></svg>"
            );
            let icon = crate::icon::decode(svg.as_bytes()).expect("a drawing");
            let (middle, bottom) = (icon.width as usize / 2, icon.height as usize - 5);
            assert_eq!(pixel(&icon, middle, 5), [255, 100, 26, 255], "{size}");
            assert_eq!(pixel(&icon, middle, bottom), [0; 4], "{size}");
        }
        assert!(crate::icon::decode(b"<!doctype html><p>Not found").is_none());
        assert!(crate::icon::decode(b"").is_none());
    }
}
