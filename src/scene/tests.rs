use super::*;
use crate::app::{App, Key};
use crate::config::Config;
use crate::editor::Edit;

/// Apex with its own commands and two quicklinks, one of them taking an
/// argument.
fn app() -> App {
    let config = Config::from_text(
        "[quicklinks.gh]\nname = \"Search GitHub\"\nlink = \"https://github.com/search?q={query}\"\n\
         [quicklinks.docs]\nname = \"Docs\"\nlink = \"https://docs.rs\"\n",
    );
    let links = crate::plugins::quicklinks::Quicklinks::new(
        config.subtables("quicklinks"),
        crate::plugin::Aliases::new([("d".into(), "docs".into())].into()),
    );
    let mut app = App::bare(&config);
    app.look.translucent = true;
    app.plugins = vec![
        Box::new(links),
        Box::<crate::plugins::commands::Commands>::default(),
    ];
    app.refresh_on_show();
    app
}

fn place(app: &App, dpi: f32) -> Placement {
    let pixels = |dips: f32| (dips * dpi / 96.0).round() as u32;
    Placement {
        width: pixels(WINDOW_WIDTH),
        height: pixels(app.content_height()),
        dpi,
        opacity: 1.0,
    }
}

fn renderer(place: &Placement) -> Renderer {
    let mut renderer = Renderer::new(&Look::default()).expect("a renderer");
    renderer.canvas.without_window(place);
    renderer
}

#[test]
fn drawing_only_what_changed_gives_the_same_picture_as_drawing_it_all() {
    type Setup = fn(&mut App);
    let setups: [(&str, Setup); 4] = [
        ("search", |_| {}),
        ("typed", |a| {
            a.edit(Edit::Text("git"));
        }),
        ("argument", |a| {
            a.edit(Edit::Text("git"));
            a.key(Key::Tab, false, false);
        }),
        ("form", |a| {
            a.edit(Edit::Text("create quicklink"));
            a.key(Key::Enter, false, false);
        }),
    ];
    for (name, setup) in setups {
        for dpi in [96.0, 144.0, 160.0] {
            let mut app = app();
            setup(&mut app);
            let place = place(&app, dpi);
            let mut r = renderer(&place);
            app.caret_visible = false;
            r.draw(&app.frame(), &place, Band::ALL);
            let without = r.canvas.drawn();
            app.caret_visible = true;
            r.draw(&app.frame(), &place, app.caret_band().expect(name));
            let part = r.canvas.drawn();
            r.draw(&app.frame(), &place, Band::ALL);
            assert!(part == r.canvas.drawn(), "{name} at {dpi}");
            assert!(part != without, "{name} at {dpi}: no caret");
        }
    }
}

#[test]
fn moving_to_a_screen_of_another_scale_leaves_nothing_of_the_old_one() {
    let app = app();
    let (small, large) = (place(&app, 96.0), place(&app, 144.0));
    let mut r = renderer(&small);
    r.draw(&app.frame(), &small, Band::ALL);
    r.canvas.without_window(&large);
    r.draw(&app.frame(), &large, Band::ALL);
    let moved = r.canvas.drawn();
    let mut r = renderer(&large);
    r.draw(&app.frame(), &large, Band::ALL);
    assert!(moved == r.canvas.drawn());
}

#[test]
fn the_window_is_see_through_only_when_there_is_a_blur_behind_it() {
    let mut app = app();
    let place = place(&app, 96.0);
    // Of a pixel in the empty part of the search bar.
    let mut alpha = |translucent| {
        app.look.translucent = translucent;
        let mut r = renderer(&place);
        r.draw(&app.frame(), &place, Band::ALL);
        r.canvas.drawn()[((10 * place.width + 400) * 4 + 3) as usize]
    };
    assert_eq!(alpha(false), 255);
    assert!((1..255).contains(&alpha(true)));
}

#[test]
fn a_click_lands_on_the_nearest_letter_of_any_length() {
    let c = Canvas::new(None).unwrap();
    // One, two, three and four bytes long.
    let text = "aé€😀z";
    let ends: Vec<usize> = text
        .char_indices()
        .map(|(i, _)| i)
        .chain([text.len()])
        .collect();
    for &end in &ends {
        let x = c.measure(&text[..end], Font::Input);
        assert_eq!(c.hit(text, Font::Input, x + 0.5), Some(end));
        assert_eq!(c.hit(text, Font::Input, x - 0.5), Some(end));
    }
    assert_eq!(c.hit(text, Font::Input, -50.0), Some(0));
    assert_eq!(c.hit(text, Font::Input, 5000.0), Some(text.len()));
    assert_eq!(c.hit("", Font::Input, 10.0), Some(0));
}

#[test]
fn spaces_count_towards_the_width() {
    // Or the caret would stay put while they are typed.
    let c = Canvas::new(None).unwrap();
    assert_eq!(c.measure("", Font::Input), 0.0);
    assert!(c.measure("a  ", Font::Input) > c.measure("a ", Font::Input));
    assert!(c.measure("a ", Font::Input) > c.measure("a", Font::Input));
}

/// What apex looks like here, with the apps of this machine, in files under
/// `target/pictures`: for a look at a system one does not have.
///
/// ```text
/// cargo test -- --ignored pictures
/// ```
#[test]
#[ignore = "writes files, and lists the apps of this machine"]
fn pictures() {
    let dir = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("target/pictures");
    std::fs::create_dir_all(&dir).expect("target can be written to");
    let index = crate::appindex::build(&[]);
    println!("{} apps", index.apps.len());
    let mut app = app();
    app.plugins
        .push(Box::new(crate::plugins::search::Search::with_index(
            index,
            Default::default(),
        )));
    let place = place(&app, 192.0);
    let shoot = |app: &mut App, name: &str| {
        for dark in [true, false] {
            app.look.dark = dark;
            let mut r = renderer(&place);
            r.draw(&app.frame(), &place, Band::ALL);
            let theme = if dark { "dark" } else { "light" };
            let picture = bmp(&place, &r.canvas.drawn(), if dark { 60 } else { 200 });
            std::fs::write(dir.join(format!("{name}-{theme}.bmp")), picture).expect("written");
        }
    };
    app.refresh_on_show();
    shoot(&mut app, "summoned");
    app.edit(Edit::Text("set"));
    shoot(&mut app, "typed");
    app.open_actions();
    shoot(&mut app, "actions");
    app.close_panel();
    app.clear_query();
    app.edit(Edit::Text("git"));
    app.key(Key::Tab, false, false);
    app.edit(Edit::Text("rust"));
    shoot(&mut app, "argument");
}

/// A picture file of a frame, over a plain gray.
fn bmp(place: &Placement, bgra: &[u8], gray: u8) -> Vec<u8> {
    let mut file = b"BM".to_vec();
    file.extend((54 + bgra.len() as u32).to_le_bytes());
    file.extend([0, 0, 0, 0, 54, 0, 0, 0, 40, 0, 0, 0]);
    file.extend(place.width.to_le_bytes());
    file.extend((-(place.height as i32)).to_le_bytes());
    file.extend([1, 0, 32, 0]);
    file.extend([0; 24]);
    for pixel in bgra.chunks(4) {
        let through = |c: u8| c.saturating_add(((255 - pixel[3]) as u32 * gray as u32 / 255) as u8);
        file.extend([through(pixel[0]), through(pixel[1]), through(pixel[2]), 255]);
    }
    file
}
