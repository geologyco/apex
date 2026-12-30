# Changelog

What is new in each version.

<!-- One line to a paragraph: this becomes the release notes, where GitHub keeps line breaks. -->

## v0.7.1: Opens sooner on Windows and Linux, and takes half the memory on a Mac

### Faster and lighter

| | v0.7.0 | v0.7.1 |
|---|---|---|
| Hotkey to window, on Windows | 8.4 ms | 3.4 ms |
| The same, the first time after Apex started | 98 ms | 4 ms |
| Key to window, on Linux | 18.6 ms | 10.1 ms |
| Memory on macOS, with what it runs for Apex | 40 MB | 20 MB |

- On Windows the next window is drawn ahead, while Apex is hidden.
- On Linux the command that your key runs no longer loads what only drawing needs, which was most of its time.
- On macOS the system no longer looks for codes from Messages and Mail to fill into the search bar. That took three helpers, with more memory than Apex itself.

### Fixed

- On Linux the list crept along under two fingers on a touchpad.

### Good to know

- You can [try Apex in your browser](https://shiva.computer/apex) now: the page runs Apex itself.
- [How it compares](https://github.com/shivajreddy/apex/tree/main/compare) to Raycast and Switchblade is measured, with the code to do it yourself.
- To build it on Linux you no longer need the headers of cairo and pango.

## v0.7.0: macOS and Linux, a calculator, window switcher, clipboard history and extensions

### On every system

Apex now runs on macOS 11 and later, and Linux is in a release for the first time. It is one program with a native window on each system, and does the same everywhere. There are downloads for all of them, so you no longer need Rust to install it.

### New

- **Calculator.** `12 * (3 + 4)`, `20% of 150`, `12.5 km in mi` or `0xff in bin`: the answer is the first row as you type, and `Enter` copies it.
- **Switch Windows** lists the open windows, to jump to one by its title or app.
- **Clipboard History** lists the last 100 texts you copied. It is off until you turn it on, only ever in memory, and leaves out what password managers mark as secret.
- **System commands**: lock, sleep, log out, restart, shut down and empty the trash. Those that close or delete something ask first.
- **Extensions.** A script with the line `apex: list` in a comment near its top opens a list of what it prints. Pick a row to open its link, or to run the script again with it.
- **Website icons.** A quicklink to a website has that website's icon.
- **Apex: Settings** changes the common settings right there, in effect at once. `Apex: Reload` picks up everything in the config, the hotkey too.
- **Pin to Top**, **Copy Path** and **Copy Link** behind `Ctrl+K`.
- Your own colours and font, with `[theme.dark]`, `[theme.light]` and `font`.
- An app that you install or remove shows up or goes by itself.

### Faster and smaller

| | Before | v0.7.0 |
|---|---|---|
| Hotkey to window, on Windows | 12 ms | 8 ms |
| Memory once hidden again, on Windows | 10 MB | 7.6 MB |
| Work for a typed letter, with 300 apps | 53 µs | 10 µs |

### Good to know

- Apex now uses the network, for one thing: the icon of a website that a quicklink leads to. It asks that website once, and nobody else. `website_icons = false` turns it off.
- The [guide](https://github.com/shivajreddy/apex/blob/main/docs/GUIDE.md) has every feature and setting.

## Earlier versions

| Version | |
|---|---|
| [v0.6.6](https://github.com/shivajreddy/apex/releases/tag/v0.6.6) | Run scripts, script folders |
| [v0.6.5](https://github.com/shivajreddy/apex/releases/tag/v0.6.5) | Start at login on battery |
| [v0.6.4](https://github.com/shivajreddy/apex/releases/tag/v0.6.4) | Quicklink arguments in the search bar, Raycast's placeholders |
| v0.6.3 | Run as Administrator action for apps |
| v0.6.2 | Close the Start menu when summoned over it |
| v0.6.1 | Quicklink aliases, Esc steps back to the actions panel |
| v0.6.0 | Sources & Commands view, interactive scrollbar, pill polish |
| v0.5.1 | Genuinely live backdrop, visible scrollbar |
| v0.5.0 | Live acrylic, result categories, mouse-scroll fix |
| v0.4.0 | Runs elevated so the hotkey works over admin windows; self-rendered acrylic backdrop; fixed window size; reliable summon; alias-pill polish |
| v0.3.0 | Out-of-process app index, shared line editor, acrylic backdrop, summon animation |
| v0.2.2 | Hide entries, extra source folders, and management views for both |
| v0.2.1 | Sectioned and scrolling result list, mouse support |
| v0.2.0 | Frecency ranking, quicklinks, apex commands, tray icon, clipboard paste, alias pills, icon fallback |
| v0.1.0 | Global hotkey, app search with icons, launch, aliases, actions panel. First usable launcher |
