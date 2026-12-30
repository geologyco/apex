use super::*;
use crate::fuzzy::Query;

fn app() -> App {
    App::bare(&Config::from_text(""))
}

fn with(plugin: impl Plugin + 'static) -> App {
    let mut a = app();
    a.plugins.push(Box::new(plugin));
    a
}

fn row(plugin: &'static str) -> ResultItem {
    ResultItem {
        plugin,
        title: "Tools".into(),
        badge: None,
        category: "".into(),
        subtitle: "Source folder".into(),
        payload: r"D:\Tools".into(),
        score: 0,
        icon: None,
    }
}

/// An app whose list overflows the viewport, so it has a scrollbar.
fn overflowing() -> App {
    let mut a = app();
    a.results = (0..40).map(|_| row("search")).collect();
    a
}

#[test]
fn scrollbar_strip_is_not_a_row() {
    let a = overflowing();
    let y = crate::scene::INPUT_H + 1.0 + 100.0;
    let x_bar = crate::scene::WINDOW_WIDTH - 6.0;
    assert!(a.in_scrollbar(x_bar, y));
    assert!(!a.in_scrollbar(200.0, y));
    assert_eq!(
        a.row_at(x_bar, y),
        None,
        "a click on the bar must not hit a row"
    );
    assert!(a.row_at(200.0, y).is_some());
    // No overflow, no scrollbar: the strip is ordinary row space.
    let mut short = app();
    short.results = (0..3).map(|_| row("search")).collect();
    assert!(!short.in_scrollbar(x_bar, y));
}

#[test]
fn pressing_the_track_jumps_and_dragging_follows() {
    let mut a = overflowing();
    let sb = a.scrollbar().unwrap();
    // Press at the very bottom of the track: the thumb jumps under the
    // pointer, i.e. the list scrolls to the end.
    assert!(a.scrollbar_press(sb.track_top + sb.track_h));
    assert!((a.scroll - a.max_scroll()).abs() < 0.01);
    assert!(a.scroll_drag.is_some());
    // Drag back to the top of the track: scroll returns to 0.
    assert!(a.scrollbar_drag(sb.track_top));
    assert_eq!(a.scroll, 0.0);
    assert!(a.scrollbar_release());
    assert!(!a.scrollbar_release(), "release is idempotent");
    // Pressing on the thumb itself grabs it without moving anything.
    let sb = a.scrollbar().unwrap();
    assert!(!a.scrollbar_press(sb.thumb_top + 2.0));
    assert_eq!(a.scroll, 0.0);
    // ...and a drag by half the travel scrolls halfway.
    assert!(a.scrollbar_drag(sb.thumb_top + 2.0 + sb.travel() / 2.0));
    assert!((a.scroll - a.max_scroll() / 2.0).abs() < 0.5);
}

/// Regression: source rows carry no owning plugin, and open_actions used
/// to bail out when it could not find one - so Ctrl+K did nothing at all.
#[test]
fn actions_open_for_rows_that_no_plugin_owns() {
    let mut a = app();
    a.listing = Listing::Sources;
    a.results.push(row(SHELL));
    assert!(a.open_actions(), "panel should open for a shell-built row");
    match &a.mode {
        Mode::Actions { actions, .. } => {
            assert_eq!(actions.len(), 1);
            assert_eq!(actions[0].id, ACTION_REMOVE_SOURCE);
        }
        _ => panic!("expected the actions panel"),
    }
}

#[test]
fn the_offered_action_follows_the_listing() {
    for (listing, expected) in [
        (Listing::Normal, ACTION_PIN),
        (Listing::Hidden, ACTION_UNHIDE),
        (Listing::Sources, ACTION_REMOVE_SOURCE),
        (Listing::Manage, ACTION_ENTER),
    ] {
        let mut a = app();
        a.listing = listing;
        a.results.push(row(SHELL));
        assert!(a.open_actions());
        match &a.mode {
            Mode::Actions { actions, .. } => assert_eq!(actions[0].id, expected),
            _ => panic!("expected the actions panel"),
        }
    }
}

#[test]
fn no_results_means_no_panel() {
    let mut a = app();
    assert!(!a.open_actions());
}

#[test]
fn arrow_selection_clamps_and_does_not_wrap() {
    let mut a = app();
    for _ in 0..3 {
        a.results.push(row(SHELL));
    }
    // Up at the first row stays on the first row (no wrap to the last).
    a.selected = 0;
    a.move_selection(-1);
    assert_eq!(a.selected, 0);
    // Down past the last row stays on the last row.
    a.selected = 2;
    a.move_selection(1);
    assert_eq!(a.selected, 2);
    // Normal moves still work.
    a.selected = 0;
    a.move_selection(1);
    assert_eq!(a.selected, 1);
}

/// A plugin that stays out of the default list but has a catalogue -
/// the shape of apex's own commands.
struct Stub;
impl Plugin for Stub {
    fn id(&self) -> &'static str {
        "stub"
    }
    fn query(&mut self, _q: &Query, _out: &mut Vec<ResultItem>) {}
    // Enter opens a prompt directly; the one action opens the same
    // prompt from the actions panel.
    fn activate(&mut self, _item: &ResultItem, _args: &[String]) -> ActionResult {
        ActionResult::RequestText {
            prompt: "value".into(),
            action_id: "prompt",
        }
    }
    fn actions(&self, _item: &ResultItem) -> Vec<Action> {
        vec![Action {
            id: "prompt",
            label: "Prompt\u{2026}".into(),
        }]
    }
    fn run_action(&mut self, _action_id: &str, item: &ResultItem, args: &[String]) -> ActionResult {
        self.activate(item, args)
    }
    fn catalogue(&mut self, out: &mut Vec<ResultItem>) {
        for name in ["alpha", "beta"] {
            let mut r = row("stub");
            r.title = name.into();
            r.payload = name.into();
            out.push(r);
        }
    }
}

#[test]
fn sources_view_catalogues_each_plugin_and_marks_hidden_rows_off() {
    let mut a = with(Stub);
    a.hidden.set("stub", "beta", true);
    a.show(Listing::Manage);
    assert!(a.listing == Listing::Manage);
    assert_eq!(a.results.len(), 2, "every catalogued item, hidden or not");
    assert_eq!(a.sections.len(), 1);
    assert_eq!(a.sections[0].0, 0);
    assert_eq!(a.sections[0].1, "stub");
    assert_eq!(a.results[0].subtitle, "On");
    assert_eq!(a.results[1].subtitle, "Off");
    assert_eq!(a.dimmed, vec![false, true]);
    // Ctrl+K offers the toggle first, worded for the row's state, then
    // the whole-source switches.
    a.selected = 1;
    assert!(a.open_actions());
    match &a.mode {
        Mode::Actions { actions, .. } => {
            assert_eq!(actions[0].id, ACTION_ENTER);
            assert_eq!(actions[0].label, "Turn On");
            assert_eq!(actions[1].label, "Turn Off All in stub");
            assert_eq!(actions[2].label, "Turn On All in stub");
        }
        _ => panic!("expected the actions panel"),
    }
}

#[test]
fn esc_in_a_prompt_returns_to_the_actions_panel_it_came_from() {
    let mut a = with(Stub);
    a.results.push(row("stub"));
    // Ctrl+K, run the action, prompt opens.
    assert!(a.open_actions());
    assert!(a.run_panel_action() == UiOutcome::Stay);
    assert!(matches!(a.mode, Mode::TextInput { .. }));
    // Esc: back to the actions panel, same entries, not to search.
    a.close_panel();
    match &a.mode {
        Mode::Actions { actions, selected } => {
            let ids: Vec<&str> = actions.iter().map(|a| a.id).collect();
            assert_eq!(ids, ["prompt", ACTION_PIN, ACTION_HIDE]);
            assert_eq!(*selected, 0);
        }
        _ => panic!("expected to return to the actions panel"),
    }
    // Esc again from the panel closes it.
    a.close_panel();
    assert!(matches!(a.mode, Mode::Search));
    // A prompt opened by Enter has no panel behind it: Esc closes it.
    assert!(a.activate_selected() == UiOutcome::Stay);
    assert!(matches!(a.mode, Mode::TextInput { .. }));
    a.close_panel();
    assert!(matches!(a.mode, Mode::Search));
}

#[test]
fn section_range_covers_the_rows_under_one_heading() {
    let mut a = app();
    for _ in 0..5 {
        a.results.push(row(SHELL));
    }
    a.sections = vec![(0, "A".into()), (3, "B".into())];
    assert_eq!(a.section_range(1), 0..3);
    assert_eq!(a.section_range(4), 3..5);
    assert_eq!(a.section_title(4), "B");
}

#[test]
#[cfg(not(windows))]
fn folder_membership_is_one_level_deep() {
    assert!(in_folder("/opt/x", "/opt"));
    assert!(in_folder("/opt/x", "/opt/"));
    assert!(!in_folder("/opt/sub/y", "/opt"));
    assert!(!in_folder("/optical/x", "/opt"));
    assert!(!in_folder("/opt", "/opt"));
    // Whether names that differ in case are two folders is up to the system.
    assert_eq!(in_folder("/OPT/x", "/opt"), same_path("/OPT", "/opt"));
    assert_eq!(folder_name("/home/me/Tools"), "Tools");
}

#[test]
#[cfg(windows)]
fn folder_membership_is_case_insensitive_and_one_level_deep() {
    assert!(in_folder(r"D:\Tools\x.exe", r"D:\Tools"));
    assert!(in_folder(r"d:\tools\x.exe", r"D:\Tools\"));
    assert!(in_folder(r"D:\x.exe", r"D:\"), "drive root as a source");
    // A nested source folder owns its own entries: the parent must not
    // claim them, or "Turn Off All" in the parent would hide them too.
    assert!(!in_folder(r"D:\Tools\Sub\y.exe", r"D:\Tools"));
    assert!(in_folder(r"D:\Tools\Sub\y.exe", r"D:\Tools\Sub"));
    assert!(!in_folder(r"D:\Toolsmith\x.exe", r"D:\Tools"));
    assert!(!in_folder(r"D:\Tools", r"D:\Tools"));
    assert_eq!(folder_name(r"D:\Portable\Tools"), "Tools");
}

#[test]
fn the_recovery_commands_cannot_be_turned_off() {
    // A request to hide them is dropped; anything else goes through.
    let mut hidden = Hidden::new(["commands/manage".to_string()]);
    for id in ["hidden", "reload"] {
        hidden.set("commands", id, true);
    }
    assert_eq!(hidden.keys(), ["commands/reload"]);
    hidden.set("commands", "reload", false);
    assert!(hidden.keys().is_empty());
}

#[test]
fn dismissing_the_window_leaves_the_sources_view() {
    let mut a = with(Stub);
    a.show(Listing::Manage);
    assert!(a.listing == Listing::Manage);
    // What hide() calls: the next summon must open on the default list,
    // where Enter launches rather than toggles.
    a.clear_query();
    assert!(a.listing == Listing::Normal);
    assert!(a.dimmed.is_empty());
}

/// What each run of an [`Argy`] row was given.
type Runs = std::rc::Rc<std::cell::RefCell<Vec<Vec<String>>>>;

/// Rows that take arguments, the shape of quicklinks with `{argument}`
/// placeholders: `gify` (alias `g`) takes a required `search`, `pair` a
/// required `user` and an optional `repo`, and `plain` none.
struct Argy {
    runs: Runs,
}

impl Argy {
    const ROWS: [(&'static str, i32); 3] = [("gify", 3), ("pair", 2), ("plain", 1)];

    fn row(payload: &str, score: i32) -> ResultItem {
        let mut r = row("argy");
        r.title = payload.into();
        r.payload = payload.into();
        r.badge = (payload == "gify").then(|| "g".into());
        r.score = score;
        r
    }
}

impl Plugin for Argy {
    fn id(&self) -> &'static str {
        "argy"
    }
    // Every row matches; a row whose name starts with the query ranks
    // first.
    fn query(&mut self, q: &Query, out: &mut Vec<ResultItem>) {
        for (payload, score) in Self::ROWS {
            let boost = if payload.starts_with(q.text) { 10 } else { 0 };
            out.push(Self::row(payload, score + boost));
        }
    }
    fn browse(&mut self, _limit: usize, out: &mut Vec<ResultItem>) {
        for (payload, score) in Self::ROWS {
            out.push(Self::row(payload, score));
        }
    }
    fn arguments(&self, item: &ResultItem) -> Vec<Argument> {
        let arg = |name: &str, required| Argument {
            name: name.into(),
            required,
        };
        match &*item.payload {
            "gify" => vec![arg("search", true)],
            "pair" => vec![arg("user", true), arg("repo", false)],
            _ => Vec::new(),
        }
    }
    fn activate(&mut self, item: &ResultItem, args: &[String]) -> ActionResult {
        let wanted = self.arguments(item);
        let missing = wanted
            .iter()
            .enumerate()
            .any(|(i, a)| a.required && args.get(i).is_none_or(|v| v.is_empty()));
        if missing {
            return ActionResult::RequestArguments;
        }
        self.runs.borrow_mut().push(args.to_vec());
        // Dismiss rather than Close: Close records the launch, which
        // would write the real launch history.
        ActionResult::Dismiss
    }
    fn actions(&self, _item: &ResultItem) -> Vec<Action> {
        vec![Action {
            id: "open",
            label: "Open".into(),
        }]
    }
    fn run_action(&mut self, _action_id: &str, item: &ResultItem, args: &[String]) -> ActionResult {
        self.activate(item, args)
    }
}

fn argy() -> (App, Runs) {
    let runs = Runs::default();
    let plugin = Argy {
        runs: std::rc::Rc::clone(&runs),
    };
    let a = with(plugin);
    (a, runs)
}

/// Type `text` into whichever field has the caret, as WM_CHAR would.
fn type_text(a: &mut App, text: &str) {
    for unit in text.encode_utf16() {
        a.edit(Edit::Char(unit));
    }
}

fn arg_texts(a: &App) -> Vec<&str> {
    a.arg_fields().iter().map(|f| f.value.text()).collect()
}

fn arrow(motion: Motion, select: bool) -> Edit<'static> {
    Edit::Move {
        motion,
        word: false,
        select,
    }
}

fn ran(runs: &Runs) -> Vec<Vec<String>> {
    runs.borrow().clone()
}

fn strings(values: &[&str]) -> Vec<String> {
    values.iter().map(|v| v.to_string()).collect()
}

#[test]
fn tab_moves_into_the_arguments_and_esc_comes_back_out() {
    let (mut a, runs) = argy();
    type_text(&mut a, "gify");
    assert_eq!(&*a.results[a.selected].payload, "gify");
    // The selected row's argument shows after the query, empty.
    assert_eq!(a.arg_fields().len(), 1);
    assert_eq!(a.arg_fields()[0].label, "search");
    assert_eq!(a.arg_focus(), None);
    // Tab: typing fills the argument now, and is not a search.
    assert!(a.tab(false));
    assert_eq!(a.arg_focus(), Some(0));
    type_text(&mut a, "cats");
    assert_eq!(arg_texts(&a), ["cats"]);
    assert_eq!(a.query.text(), "gify");
    assert_eq!(&*a.results[a.selected].payload, "gify");
    // Esc: back to the query, the value kept. In the query there is
    // nothing to leave, so Esc goes on to dismiss.
    assert!(a.leave_args());
    assert_eq!(a.arg_focus(), None);
    assert_eq!(arg_texts(&a), ["cats"]);
    assert!(!a.leave_args());
    // Enter runs the row with what was typed.
    assert!(a.activate_selected() == UiOutcome::Hide);
    assert_eq!(ran(&runs), [strings(&["cats"])]);
}

#[test]
fn space_after_an_alias_jumps_into_the_first_argument() {
    let (mut a, _) = argy();
    type_text(&mut a, "g ");
    assert_eq!(a.arg_focus(), Some(0), "alias + space focuses the argument");
    assert_eq!(a.query.text(), "g", "and the space is not typed");
    // Backspace in the empty argument steps back out, deleting nothing.
    a.edit(Edit::Backspace { word: false });
    assert_eq!(a.arg_focus(), None);
    assert_eq!(a.query.text(), "g");
    // After anything but the alias, Space is just a space.
    type_text(&mut a, "ify ");
    assert_eq!(a.query.text(), "gify ");
    assert_eq!(a.arg_focus(), None);
    // Aliases are matched however they are typed.
    let (mut a, _) = argy();
    type_text(&mut a, "G ");
    assert_eq!(a.arg_focus(), Some(0));
}

#[test]
fn enter_with_a_required_argument_empty_puts_the_caret_there() {
    let (mut a, runs) = argy();
    type_text(&mut a, "gify");
    assert!(a.activate_selected() == UiOutcome::Stay);
    assert_eq!(a.arg_focus(), Some(0));
    // Blank is still empty.
    type_text(&mut a, "  ");
    assert!(a.activate_selected() == UiOutcome::Stay);
    assert!(ran(&runs).is_empty(), "nothing ran");
    type_text(&mut a, "cats ");
    assert!(a.activate_selected() == UiOutcome::Hide);
    assert_eq!(ran(&runs), [strings(&["cats"])], "values arrive trimmed");

    // With an optional argument filled in and the required one not, the
    // caret goes to the required one.
    let (mut a, runs) = argy();
    type_text(&mut a, "pair");
    assert!(a.tab(false) && a.tab(false));
    type_text(&mut a, "x");
    assert!(a.activate_selected() == UiOutcome::Stay);
    assert_eq!(a.arg_focus(), Some(0));
    type_text(&mut a, "octo");
    assert!(a.activate_selected() == UiOutcome::Hide);
    assert_eq!(ran(&runs), [strings(&["octo", "x"])]);
}

#[test]
fn the_open_action_asks_for_arguments_too() {
    let (mut a, runs) = argy();
    type_text(&mut a, "gify");
    assert!(a.open_actions());
    assert!(a.run_panel_action() == UiOutcome::Stay);
    assert!(
        matches!(a.mode, Mode::Search),
        "the panel gives way to the field"
    );
    assert_eq!(a.arg_focus(), Some(0));
    type_text(&mut a, "cats");
    assert!(a.open_actions());
    assert!(a.run_panel_action() == UiOutcome::Hide);
    assert_eq!(ran(&runs), [strings(&["cats"])]);
}

#[test]
fn tab_stops_at_either_end() {
    let (mut a, _) = argy();
    type_text(&mut a, "pair");
    let mut focus = Vec::new();
    for back in [false, false, false, true, true, true] {
        assert!(a.tab(back));
        focus.push(a.arg_focus());
    }
    assert_eq!(focus, [Some(0), Some(1), Some(1), Some(0), None, None]);
    // A row with no arguments has nowhere to go.
    let (mut a, _) = argy();
    type_text(&mut a, "pl");
    assert_eq!(&*a.results[a.selected].payload, "plain");
    assert!(!a.tab(false));
    assert!(a.arg_fields().is_empty());
}

#[test]
fn arrows_carry_on_between_the_query_and_the_arguments() {
    let (mut a, _) = argy();
    type_text(&mut a, "pair");
    // Right at the end of the query enters the first argument...
    a.edit(arrow(Motion::Right, false));
    assert_eq!(a.arg_focus(), Some(0));
    type_text(&mut a, "ab");
    // ...and at the end of that, the next one.
    a.edit(arrow(Motion::Right, false));
    assert_eq!(a.arg_focus(), Some(1));
    // Right at the end of the last stays put.
    a.edit(arrow(Motion::Right, false));
    assert_eq!(a.arg_focus(), Some(1));
    // Left from the start comes back to the end of the one before.
    a.edit(arrow(Motion::Left, false));
    assert_eq!(a.arg_focus(), Some(0));
    assert_eq!(a.args.fields[0].value.caret(), 2);
    // Inside a field the arrows only move the caret, and with Shift they
    // only select, even at the edge.
    a.edit(arrow(Motion::Left, false));
    a.edit(arrow(Motion::Left, true));
    a.edit(arrow(Motion::Left, true));
    assert_eq!(a.arg_focus(), Some(0));
    assert_eq!(a.args.fields[0].value.selected_text(), Some("a"));
    // A plain Left collapses the selection first, then crosses.
    a.edit(arrow(Motion::Left, false));
    assert_eq!(a.arg_focus(), Some(0));
    a.edit(arrow(Motion::Left, false));
    assert_eq!(a.arg_focus(), None);
    assert_eq!(a.query.caret(), "pair".len());
}

#[test]
fn arguments_belong_to_the_selected_row() {
    let (mut a, _) = argy();
    type_text(&mut a, "g ");
    type_text(&mut a, "cats");
    // Another row: its own empty fields, the caret back in the query.
    a.move_selection(1);
    assert_eq!(&*a.results[a.selected].payload, "pair");
    assert_eq!(arg_texts(&a), ["", ""]);
    assert_eq!(a.arg_focus(), None);
    // Back again: a fresh field, since what was typed went with the
    // selection.
    a.move_selection(-1);
    assert_eq!(arg_texts(&a), [""]);

    // But while the same row stays on top, editing the query keeps what
    // was typed for it.
    let (mut a, _) = argy();
    type_text(&mut a, "g ");
    type_text(&mut a, "cats");
    assert!(a.leave_args());
    type_text(&mut a, "if");
    assert_eq!(&*a.results[a.selected].payload, "gify");
    assert_eq!(arg_texts(&a), ["cats"]);
}

#[test]
fn a_click_puts_the_caret_in_the_field_under_it() {
    let (mut a, _) = argy();
    type_text(&mut a, "pair");
    a.place_caret(InputHit::Arg(1, 0), false);
    assert_eq!(a.arg_focus(), Some(1));
    type_text(&mut a, "x");
    assert_eq!(arg_texts(&a), ["", "x"]);
    a.place_caret(InputHit::Query(2), false);
    assert_eq!(a.arg_focus(), None);
    assert_eq!(a.query.caret(), 2);
    // Shift+click selects only within the field that has the caret.
    a.place_caret(InputHit::Arg(1, 0), true);
    assert_eq!(a.args.fields[1].value.selection(), None);
    // A hit past the fields changes nothing.
    a.place_caret(InputHit::Arg(5, 0), false);
    assert_eq!(a.arg_focus(), Some(1));
}

#[test]
fn the_fields_stay_out_of_sight_while_browsing() {
    let (mut a, _) = argy();
    a.clear_query();
    assert_eq!(&*a.results[a.selected].payload, "gify");
    // An empty query lists rows rather than running one, so the fields
    // wait to be used.
    assert!(a.arg_fields().is_empty());
    assert!(a.tab(false));
    assert_eq!(a.arg_fields().len(), 1);
    // Dismissing forgets what was typed, even with the same row on top.
    type_text(&mut a, "cats");
    a.clear_query();
    assert_eq!(&*a.results[a.selected].payload, "gify");
    assert!(a.arg_fields().is_empty());
    assert!(a.tab(false));
    assert_eq!(arg_texts(&a), [""]);
    // The sources view toggles rows, so nothing there takes arguments.
    a.show(Listing::Manage);
    assert!(!a.tab(false));
}

#[test]
fn esc_goes_back_one_step_at_a_time() {
    let (mut a, _) = argy();
    type_text(&mut a, "gify");
    a.key(Key::Tab, false, false);
    a.key(Key::Ctrl('k'), true, false);
    assert!(matches!(a.mode, Mode::Actions { .. }));
    // The panel, then the argument, then the window.
    assert_eq!(a.key(Key::Escape, false, false), UiOutcome::Stay);
    assert!(matches!(a.mode, Mode::Search));
    assert_eq!(a.arg_focus(), Some(0));
    assert_eq!(a.key(Key::Escape, false, false), UiOutcome::Stay);
    assert_eq!(a.arg_focus(), None);
    assert_eq!(a.key(Key::Escape, false, false), UiOutcome::Hide);
}

#[test]
fn clipboard_keys_work_on_what_is_selected() {
    let (mut a, _) = argy();
    type_text(&mut a, "one two");
    // Nothing is: nothing to copy, and nothing goes.
    assert_eq!(a.key(Key::Ctrl('c'), true, false), UiOutcome::Stay);
    assert_eq!(a.key(Key::Ctrl('x'), true, false), UiOutcome::Stay);
    a.key(Key::Left, true, true);
    let two = || UiOutcome::Copy("two".to_string());
    assert_eq!(a.key(Key::Ctrl('c'), true, false), two());
    assert_eq!(a.key(Key::Insert, true, false), two());
    assert_eq!(a.key(Key::Insert, false, false), UiOutcome::Stay);
    assert_eq!(a.query.text(), "one two");
    assert_eq!(a.key(Key::Delete, false, true), two());
    assert_eq!(a.query.text(), "one ");
    assert_eq!(a.key(Key::Ctrl('v'), true, false), UiOutcome::Paste);
    assert_eq!(a.key(Key::Insert, false, true), UiOutcome::Paste);
}

#[test]
fn the_pointer_selects_once_it_moves_and_a_click_runs() {
    let (mut a, runs) = argy();
    a.refresh_on_show();
    let last = crate::scene::INPUT_H + crate::scene::row_offset(&a.sections, 2) + 9.0;
    // Coming up under a pointer that rests there says where it is, too.
    assert!(!a.pointer_moved(100.0, last));
    assert_eq!(a.selected, 0);
    assert!(a.pointer_moved(101.0, last));
    assert_eq!(&*a.results[a.selected].payload, "plain");
    // Let go beside the window: called off.
    assert_eq!(a.pointer_released(-20.0, last, false), UiOutcome::Stay);
    assert!(ran(&runs).is_empty());
    assert_eq!(a.pointer_released(101.0, last, false), UiOutcome::Hide);
    assert_eq!(ran(&runs).len(), 1);
}

#[test]
fn under_an_open_panel_the_list_is_out_of_reach() {
    let (mut a, runs) = argy();
    a.refresh_on_show();
    a.key(Key::Ctrl('k'), true, false);
    let x = crate::scene::WINDOW_WIDTH - 60.0;
    let second = (0..a.content_height() as i32)
        .map(|y| y as f32)
        .find(|y| matches!(a.panel_hit(x, *y), Some(PanelHit::Row(1))))
        .unwrap();
    a.pointer_moved(x, second);
    assert!(a.pointer_moved(x, second + 1.0));
    assert!(matches!(a.mode, Mode::Actions { selected: 1, .. }));
    // Beside the panel, on a row of the list: closes it, runs nothing.
    let y = crate::scene::INPUT_H + crate::scene::ROW_H * 2.0;
    assert!(!a.pointer_moved(60.0, y));
    assert_eq!(a.pointer_released(60.0, y, false), UiOutcome::Stay);
    assert!(matches!(a.mode, Mode::Search));
    assert_eq!(a.selected, 0);
    assert!(ran(&runs).is_empty());
}

/// Rows that change while apex is up, as the applications do when a new
/// index comes in.
struct Live(std::rc::Rc<std::cell::RefCell<Vec<&'static str>>>);

impl Plugin for Live {
    fn id(&self) -> &'static str {
        "live"
    }
    fn query(&mut self, _q: &Query, out: &mut Vec<ResultItem>) {
        out.extend(self.0.borrow().iter().map(|name| ResultItem {
            payload: (*name).into(),
            ..row("live")
        }));
    }
    fn browse(&mut self, _limit: usize, out: &mut Vec<ResultItem>) {
        self.query(&Query::new(""), out);
    }
    fn activate(&mut self, _item: &ResultItem, _args: &[String]) -> ActionResult {
        ActionResult::Dismiss
    }
}

#[test]
fn when_the_list_changes_the_selected_row_stays_selected() {
    let rows = std::rc::Rc::new(std::cell::RefCell::new(vec!["b", "c"]));
    let mut a = with(Live(rows.clone()));
    let selected = |a: &App| a.results[a.selected].payload.to_string();
    a.refresh_on_show();
    // Except at the top, where the best match belongs.
    rows.borrow_mut().insert(0, "a");
    a.list_changed();
    assert_eq!(selected(&a), "a");
    a.move_selection(2);
    rows.borrow_mut().insert(0, "new");
    a.list_changed();
    assert_eq!(selected(&a), "c");
    // Gone: the one nearest to where it was.
    rows.borrow_mut().pop();
    a.list_changed();
    assert_eq!(selected(&a), "b");
    // A panel belongs to its row, so the list waits until it closes.
    assert!(a.open_actions());
    rows.borrow_mut().clear();
    a.list_changed();
    assert_eq!(selected(&a), "b");
}

#[test]
fn a_summon_tells_whether_the_list_is_still_what_it_was() {
    let rows = std::rc::Rc::new(std::cell::RefCell::new(vec!["b", "c"]));
    let mut a = with(Live(rows.clone()));
    a.dismissed();
    assert!(!a.refresh_on_show());
    a.edit(Edit::Char('b' as u16));
    a.dismissed();
    assert!(!a.refresh_on_show());
    rows.borrow_mut().pop();
    assert!(a.refresh_on_show());
    // The same rows in the same order, but the first under another heading.
    let mut a = with(Viewy::default());
    a.dismissed();
    a.pinned.push("viewy/fruit".into());
    assert!(a.refresh_on_show());
    assert_eq!(payloads(&a), ["fruit", "wipe", "copy"]);
}

/// A plugin with a view, a row that asks first, and one that copies.
#[derive(Default)]
struct Viewy {
    closed: std::rc::Rc<std::cell::Cell<usize>>,
}

impl Plugin for Viewy {
    fn id(&self) -> &'static str {
        "viewy"
    }
    fn query(&mut self, q: &Query, out: &mut Vec<ResultItem>) {
        for name in ["fruit", "wipe", "copy"] {
            if q.filter(&crate::fuzzy::Target::new(name)).is_some() {
                out.extend(self.item_for(name));
            }
        }
    }
    fn item_for(&mut self, payload: &str) -> Option<ResultItem> {
        let mut r = row("viewy");
        r.title = payload.into();
        r.payload = payload.into();
        r.badge = (payload == "fruit").then(|| "f".into());
        Some(r)
    }
    fn browse(&mut self, _limit: usize, out: &mut Vec<ResultItem>) {
        for name in ["fruit", "wipe", "copy"] {
            if !out.iter().any(|i| &*i.payload == name) {
                out.extend(self.item_for(name));
            }
        }
    }
    fn takes_alias(&self, _payload: &str) -> bool {
        true
    }
    fn has_view(&self, payload: &str) -> bool {
        payload == "fruit"
    }
    fn view(&mut self, _payload: &str, q: &Query, out: &mut Vec<ResultItem>) -> Note {
        for name in ["pear", "apple", "peach"] {
            if q.filter(&crate::fuzzy::Target::new(name)).is_some() {
                out.extend(self.item_for(name));
            }
        }
        "no fruit".into()
    }
    fn view_closed(&mut self) {
        self.closed.set(self.closed.get() + 1);
    }
    fn activate(&mut self, item: &ResultItem, _args: &[String]) -> ActionResult {
        match &*item.payload {
            "wipe" => ActionResult::Choose(vec![
                Action {
                    id: "cancel",
                    label: "Cancel".into(),
                },
                Action {
                    id: "wipe",
                    label: "Wipe".into(),
                },
            ]),
            name => ActionResult::Copy(name.to_string()),
        }
    }
    fn run_action(&mut self, id: &str, _item: &ResultItem, _args: &[String]) -> ActionResult {
        match id {
            "wipe" => ActionResult::Dismiss,
            _ => ActionResult::Done,
        }
    }
}

fn payloads(a: &App) -> Vec<&str> {
    a.results.iter().map(|i| &*i.payload).collect()
}

#[test]
fn a_view_is_a_list_of_its_own_until_it_is_left() {
    let plugin = Viewy::default();
    let closed = plugin.closed.clone();
    let mut a = with(plugin);
    type_text(&mut a, "fru");
    assert_eq!(a.activate_selected(), UiOutcome::Stay);
    // In the order the plugin gave, and named in the search bar.
    assert_eq!(payloads(&a), ["pear", "apple", "peach"]);
    assert_eq!(a.frame().view, Some("fruit"));
    assert_eq!(a.query.text(), "");
    // Typing filters it, and asks for nothing else.
    type_text(&mut a, "pea");
    assert_eq!(payloads(&a), ["pear", "peach"]);
    type_text(&mut a, "x");
    assert!(payloads(&a).is_empty());
    assert_eq!(a.frame().note, "no fruit");
    // Esc: back to the default list, and once more to dismiss.
    assert_eq!(a.key(Key::Escape, false, false), UiOutcome::Stay);
    assert_eq!(a.frame().view, None);
    // What was opened last is among the suggestions now.
    assert_eq!(payloads(&a), ["fruit", "wipe", "copy"]);
    assert_eq!(a.sections[0], (0, SUGGESTIONS.into()));
    assert_eq!(a.key(Key::Escape, false, false), UiOutcome::Hide);
    assert_eq!(closed.get(), 1);

    // Its alias and Space open it too, and Backspace with nothing left to
    // delete leaves it, as does hiding the window.
    type_text(&mut a, "f ");
    assert_eq!(a.frame().view, Some("fruit"));
    a.edit(Edit::Backspace { word: false });
    assert_eq!(a.frame().view, None);
    type_text(&mut a, "f ");
    a.clear_query();
    assert_eq!(a.frame().view, None);
    assert_eq!(closed.get(), 3);

    // From the actions panel, whose first entry is what Enter does.
    type_text(&mut a, "fruit");
    assert!(a.open_actions());
    assert_eq!(a.run_panel_action(), UiOutcome::Stay);
    assert_eq!(a.frame().view, Some("fruit"));
    // Its rows are fleeting: nothing to pin, hide or name.
    assert!(!a.open_actions());
}

#[test]
fn a_row_can_copy_or_ask_first() {
    let mut a = with(Viewy::default());
    type_text(&mut a, "copy");
    assert_eq!(a.activate_selected(), UiOutcome::Take("copy".to_string()));
    a.clear_query();
    type_text(&mut a, "wipe");
    // Enter twice is a habit, and gets out of it again.
    assert_eq!(a.key(Key::Enter, false, false), UiOutcome::Stay);
    assert!(matches!(&a.mode, Mode::Actions { actions, .. } if actions.len() == 2));
    assert_eq!(a.key(Key::Enter, false, false), UiOutcome::Stay);
    assert!(matches!(a.mode, Mode::Search));
    a.key(Key::Enter, false, false);
    a.key(Key::Down, false, false);
    assert_eq!(a.key(Key::Enter, false, false), UiOutcome::Hide);
}

#[test]
fn what_is_pinned_and_named_is_kept_in_the_config() {
    if let Some(path) = crate::config::config_path() {
        let _ = std::fs::remove_file(path);
    }
    let mut a = with(Viewy::default());
    a.refresh_on_show();
    let pick = |a: &mut App, action: &str| {
        assert!(a.open_actions());
        let Mode::Actions { actions, selected } = &mut a.mode else {
            panic!("no panel");
        };
        *selected = actions.iter().position(|x| x.id == action).expect(action);
        a.run_panel_action()
    };
    // Pinned: on top under a heading of its own, and nowhere else.
    a.move_selection(2);
    pick(&mut a, ACTION_PIN);
    assert_eq!(payloads(&a), ["copy", "fruit", "wipe"]);
    assert_eq!(a.sections[0], (0, PINNED_TITLE.into()));
    assert_eq!(a.sections[1], (1, COMMANDS.into()));
    assert_eq!(Config::load().list_values(PINNED), ["viewy/copy"]);
    // Named: an alias in the form the config can hold.
    let copy = a.results.iter().position(|i| &*i.payload == "copy");
    a.selected = copy.unwrap();
    pick(&mut a, ACTION_SET_ALIAS);
    type_text(&mut a, "My C");
    a.submit_text_input();
    assert_eq!(a.aliases.of("copy").as_deref(), Some("my-c"));
    assert_eq!(Config::load().aliases_map()["my-c"], "copy");
    pick(&mut a, ACTION_REMOVE_ALIAS);
    assert_eq!(a.aliases.of("copy"), None);
    assert!(Config::load().aliases_map().is_empty());
    pick(&mut a, ACTION_UNPIN);
    assert_eq!(payloads(&a), ["fruit", "wipe", "copy"]);
    assert!(Config::load().list_values(PINNED).is_empty());
}

#[test]
fn a_setting_is_changed_in_its_view_and_holds_at_once() {
    if let Some(path) = crate::config::config_path() {
        let _ = std::fs::remove_file(path);
    }
    let config = "[plugins]\nsearch = false\nscripts = false\n";
    let mut a = App::new(&Config::from_text(config));
    let ids = |a: &App| a.plugins.iter().map(|p| p.id()).collect::<Vec<_>>();
    assert_eq!(
        ids(&a),
        ["quicklinks", "windows", "system", "calculator", "commands"]
    );
    assert!(!a.watches_clipboard());
    type_text(&mut a, "settings");
    assert_eq!(a.activate_selected(), UiOutcome::Stay);
    assert_eq!(a.frame().view, Some("Settings"));
    // To the one meant, by typing, and on to its next value.
    let change = |a: &mut App, name: &str| {
        a.query.clear();
        type_text(a, name);
        let changed = a.activate_selected();
        assert_eq!(changed, UiOutcome::Shell(ShellCommand::Settings));
    };
    change(&mut a, "theme");
    assert_eq!(a.results[0].subtitle, "Dark");
    assert_eq!(a.forced_dark, Some(true));
    assert_eq!(Config::load().string("appearance", "theme"), Some("dark"));
    // There is no file with those two off, so they are back on.
    change(&mut a, "clipboard");
    assert!(a.watches_clipboard());
    change(&mut a, "calculator");
    assert!(!ids(&a).contains(&"calculator"));
    change(&mut a, "calculator");
    assert!(ids(&a).contains(&"calculator"));
    // Out by Esc, like any view.
    assert_eq!(a.key(Key::Escape, false, false), UiOutcome::Stay);
    assert!(a.listing == Listing::Normal);
}
