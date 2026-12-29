//! How long apex takes over what it does on every key and at every summon,
//! and a budget for each, so that it stays fast:
//!
//! ```text
//! cargo test --release -- --ignored --nocapture budget
//! ```
//!
//! The budgets are many times what a laptop needs, since the machines CI runs
//! on are slow and shared. What they catch is work that has begun to grow
//! with the length of the list, or to happen twice.

use std::hint::black_box;
use std::sync::Arc;
use std::time::{Duration, Instant};

use crate::app::App;
use crate::appindex::{self, AppIndex, IndexedApp};
use crate::config::Config;
use crate::editor::Edit;
use crate::plugin::{Aliases, Icon, Plugin};
use crate::plugins::{
    calculator::Calculator, clipboard::Clipboard, commands::Commands, quicklinks::Quicklinks,
    search::Search, system::System, windows::Windows,
};
use crate::scene::{Band, Look, Placement, Renderer, WINDOW_WIDTH};

/// As many apps as asked for, named the way apps are, a quarter of them
/// sharing one icon.
fn index(apps: usize) -> AppIndex {
    const FIRST: [&str; 12] = [
        "Visual", "Google", "Remote", "System", "Disk", "Audio", "Photo", "Network", "GNU", "Task",
        "Font", "Open",
    ];
    const SECOND: [&str; 10] = [
        "Studio", "Chrome", "Desktop", "Settings", "Manager", "Editor", "Viewer", "Monitor",
        "Terminal", "Player",
    ];
    let icon = |shade: usize| Arc::new(Icon::new(52, 52, vec![shade as u8; 52 * 52 * 4]));
    let shared = icon(0);
    AppIndex {
        apps: (0..apps)
            .map(|i| IndexedApp {
                name: format!("{} {} {i}", FIRST[i % 12], SECOND[i / 12 % 10]).into(),
                app_id: format!("org.example.app-{i}.desktop").into(),
                icon: Some(if i % 4 == 0 { shared.clone() } else { icon(i) }),
            })
            .collect(),
        ..Default::default()
    }
}

/// Apex with that many apps, twenty quicklinks and every other plugin that
/// does not read from this machine.
fn app(apps: usize) -> App {
    let config: String = (0..20)
        .map(|i| {
            format!("[quicklinks.link{i}]\nname = \"Link {i}\"\nlink = \"https://x.dev/{i}\"\n")
        })
        .collect();
    let config = Config::from_text(&config);
    let aliases = Aliases::new([("vsc".into(), "org.example.app-0.desktop".into())].into());
    let plugins: Vec<Box<dyn Plugin>> = vec![
        Box::new(Search::with_index(index(apps), aliases.clone())),
        Box::new(Quicklinks::new(
            config.subtables("quicklinks"),
            aliases.clone(),
        )),
        Box::new(Windows::new(aliases.clone())),
        Box::new(Clipboard::new(aliases.clone())),
        Box::new(System::new(aliases)),
        Box::<Calculator>::default(),
        Box::<Commands>::default(),
    ];
    let mut app = App::bare(&config);
    app.plugins = plugins;
    app
}

/// Run `work` until its times settle; the middle one, and the one that only
/// one in a hundred is above.
fn time(mut work: impl FnMut()) -> (Duration, Duration) {
    let mut times: Vec<Duration> = (0..1000)
        .map(|_| {
            let started = Instant::now();
            work();
            started.elapsed()
        })
        .collect();
    times.sort();
    (times[500], times[990])
}

#[test]
#[ignore = "takes a while, and says nothing about a debug build"]
fn budget() {
    let mut over = Vec::new();
    let mut check = |what: &str, budget: u64, (middle, worst): (Duration, Duration)| {
        println!("{what:<28} {middle:>10.1?}  p99 {worst:>10.1?}  budget {budget} µs");
        if middle > Duration::from_micros(budget) {
            over.push(what.to_string());
        }
    };

    for (apps, budget) in [(300, 200), (1000, 500), (5000, 2500)] {
        let mut app = app(apps);
        let mut keys = "visual studio|settings|term|vsc|zz|link 7|quit|12 * (3 + 4) km in mi|"
            .encode_utf16()
            .cycle();
        let key = || match keys.next() {
            Some(124) | None => app.clear_query(),
            Some(unit) => {
                app.edit(Edit::Char(unit));
            }
        };
        check(&format!("a key, {apps} apps"), budget, time(key));
    }

    let mut app = app(300);
    app.refresh_on_show();
    let place = Placement {
        width: (WINDOW_WIDTH * 1.5) as u32,
        height: (app.content_height() * 1.5) as u32,
        dpi: 144.0,
        opacity: 1.0,
    };
    let mut look = Look::default();
    look.translucent = true;
    let renderer = || {
        let mut renderer = Renderer::new(&look).expect("a renderer");
        renderer.canvas.without_window(&place);
        renderer
    };
    let summon = || {
        app.refresh_on_show();
        renderer().draw(&app.frame(), &place, Band::ALL);
    };
    check("a summon", 5000, time(summon));
    let mut drawn = renderer();
    drawn.draw(&app.frame(), &place, Band::ALL);
    let frame = || drawn.draw(&app.frame(), &place, Band::ALL);
    check("a frame", 2500, time(frame));
    let caret = app.caret_band().expect("the caret is in the search bar");
    let blink = || drawn.draw(&app.frame(), &place, caret);
    check("a blink of the caret", 500, time(blink));

    let dir = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("target");
    let path = dir.join("bench-index.bin");
    std::fs::write(&path, appindex::encode(&index(300))).expect("target can be written to");
    let read = || drop(black_box(appindex::read(&path)));
    check("reading an index of 300", 1000, time(read));

    assert!(over.is_empty(), "over budget: {over:?}");
}
