# Architecture

Apex is one native program per system, built from one portable core and one
folder of code for each system. The build picks the folder, so nothing is
looked up at run time and no system carries the code of another.

```text
src/
  app/        what each key, click and summon does to the state
  scene/      what the window looks like: layout, colours, everything drawn
  plugins/    what can be found: apps, quicklinks, scripts, windows, ...
  plugin.rs   what a plugin is
  config/     config.toml: reading it, and changing it line by line
  editor.rs   a line of text with a caret, for every field
  fuzzy.rs    how well a name matches what was typed
  frecency.rs what is used often and lately ranks higher
  appindex.rs, favicons.rs   what helper processes gather, and the files of it
  bench.rs    the time budget
  platform/
    windows/  Win32, Direct2D, DirectWrite
    linux/    Wayland, Cairo, Pango
    macos/    AppKit, Core Graphics, Core Text
    unix/     what the last two have in common
    web/      a page: WebAssembly and a canvas, for the website
```

Everything outside `platform/` is portable and tested without a window.

## From a key to a picture

1. The window of the system says which key was pressed: a `Key`, or an `Edit`
   for typed text. It decides nothing itself.
2. `App::key` or `App::edit` changes the state. For a change of the query it
   asks each plugin for its matches, ranks them, and keeps the best 400.
3. It answers with a `UiOutcome`: stay, hide, copy, or something only a window
   can do.
4. The window asks for a frame. `App::frame` lends the state to `scene`, which
   draws it with the system's `Canvas`: rectangles, icons and lines of text.

So a key does the same on every system, and a frame looks the same but for the
fonts. A test drives `App` as a window would and looks at the state, or draws
into memory and looks at the pixels.

## Plugins

A plugin answers to `query` with rows and does something for the row that is
picked. The trait in [`plugin.rs`](../src/plugin.rs) has the rest, all
optional: arguments typed in the search bar, actions behind Ctrl+K, forms, and
views, which are lists of a plugin's own.

- One that is off in `[plugins]` is never made: no memory, no thread, no time.
- While a view is open only its plugin is asked for anything. That is why the
  clipboard history and the open windows are views, not rows among the apps.
- Aliases, launch history, pinning and hiding belong to the shell, so every
  plugin has them for nothing.

Scripts are how others extend Apex. A script in a script folder is a command,
and one with the line `# apex: list` is an extension: what it prints becomes a
list to pick from. It runs only once it is opened, in a process of its own, so
it can neither slow Apex down nor take it with it.

## Staying fast and light

A launcher is idle for all but a few seconds of the day, and has to be there in
the instant it is wanted. What follows from that:

- **Heavy work happens in a process that ends.** Listing the apps of a system
  and drawing their icons loads tens of libraries that never unload. So
  `apex --index` does it, writes a file, and is gone; `apex --favicons` does
  the same for the icons of websites. The launcher reads the names from that
  file, and an icon only once its row is on screen.
- **Nothing is loaded before it is needed.** On Linux a key runs `apex` to tell
  the one that waits to show itself. It never draws, so Cairo, Pango and the
  thirty libraries they bring are loaded with the first call of each.
- **Nothing is made on a key press that can be shared.** Texts and icons of
  rows are `Arc`s, names are lowered and split once, and matching a name takes
  no memory.
- **Only what changed is drawn.** A blink of the caret redraws the search bar,
  a wheel turn the list.
- **Hidden, it keeps only what a summon would have to wait for:** the fonts,
  and on Windows the first frame, which is drawn ahead. Icons on screen and
  the results go.
- **No waking up.** The caret's timer runs while the window is up. On Linux and
  Windows the system tells of a copied text; macOS has to be asked, so there a
  timer runs while the clipboard history is on, and only then.
- **No libraries for small things.** The TOML, the index file, the calculator
  and the icons with no file are a few hundred lines each.

[`bench.rs`](../src/bench.rs) holds this to a budget, which CI enforces on every
system: a key, a summon, a frame, a blink and reading the index.

```sh
cargo test --release -- --ignored --nocapture budget
```

## What a system has to provide

`platform/<system>/` has these modules, and the rest of Apex calls them by the
same names everywhere (`crate::launch`, `crate::icon`, ...).

| Module | |
|---|---|
| `window` | `run` starts Apex and stays until it quits: one at a time, the window, keys, mouse, clipboard, hotkey and tray icon. `list_changed` is for other threads to say there is news. |
| `canvas` | `Canvas`: `begin` and `end` a frame, `fill`, `fill_round`, `stroke_round`, `clip`, `image`, `text`, and to measure text `measure`, `ink` and `hit`. `rest` lets go of what is quick to make again. |
| `apps` | `list` every app, `launch` one, say which `folders` change when one comes or goes, and which files of a source folder are launchable. |
| `icon` | An `Icon` for a file (`from_path`), of a picture in any format (`decode`), the plain ones (`stock`) and Apex's own (`app`). |
| `launch` | `open` a link, file or folder, and `reveal` one. |
| `script` | Which files are scripts, `run` one, and `read` what one prints. |
| `switcher` | `list` the open windows and `focus` one. |
| `system` | `run` one of lock, sleep, log out, restart, shut down, empty the trash. |
| `setup` | `ensure` that starting at login is as the config says. |
| `mod.rs` | `DEFAULT_CONFIG`, `DEFAULT_SCRIPT_FOLDERS`, and what the tray icon and the Ctrl key are called there. |

For drawing it has to be able to hand out the pixels of a frame in the tests
(`without_window`, `drawn`); [`scene/tests.rs`](../src/scene/tests.rs) then
checks it against the others.

`web/` is Apex for [its website](https://shiva.computer/apex), where visitors
try it. The system it runs on is [`page.js`](../src/platform/web/page.js):
files in memory, a clock, and a canvas for a window. The apps and windows it
finds are samples, and what a page cannot do, like starting an app, it says
instead. The website has a copy of `page.js` and of what this builds:

```sh
cargo build --release --target wasm32-wasip1
```

To see a scene without starting Apex, as pictures in `target/pictures`:

```sh
cargo test -- --ignored pictures
```

## Files

| | Windows | Linux | macOS |
|---|---|---|---|
| `config.toml` | `%APPDATA%\apex` | `~/.config/apex` | `~/.config/apex` |
| history, `index.bin`, `favicons.bin` | `%LOCALAPPDATA%\apex` | `~/.local/state/apex` | `~/.local/state/apex` |

`config.toml` is the user's. Apex changes only the lines it has to, and keeps
every comment. The others can be deleted at any time.

## CI

[`ci.yml`](../.github/workflows/ci.yml) does the same on every system: lints,
tests, the budget, pictures of the scene, and then the real thing. It starts
Apex on a desktop, summons it, types, opens each view, runs a script, and keeps
a picture of every step with the run.
