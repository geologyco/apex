# Changelog

What is new in each version. For older ones, see the
[releases page](https://github.com/shivajreddy/apex/releases).

## v0.7.0: macOS and Linux, a calculator, window switcher, clipboard history and extensions

### On every system

Apex now runs on macOS 11 and later, and Linux is in a release for the first
time. It is one program with a native window on each system, and does the same
everywhere. There are downloads for all of them, so you no longer need Rust to
install it.

### New

- **Calculator.** `12 * (3 + 4)`, `20% of 150`, `12.5 km in mi` or `0xff in bin`:
  the answer is the first row as you type, and `Enter` copies it.
- **Switch Windows** lists the open windows, to jump to one by its title or app.
- **Clipboard History** lists the last 100 texts you copied. It is off until you
  turn it on, only ever in memory, and leaves out what password managers mark as
  secret.
- **System commands**: lock, sleep, log out, restart, shut down and empty the
  trash. Those that close or delete something ask first.
- **Extensions.** A script with the line `apex: list` in a comment near its top
  opens a list of what it prints. Pick a row to open its link, or to run the
  script again with it.
- **Website icons.** A quicklink to a website has that website's icon.
- **Apex: Settings** changes the common settings right there, in effect at once.
  `Apex: Reload` picks up everything in the config, the hotkey too.
- **Pin to Top**, **Copy Path** and **Copy Link** behind `Ctrl+K`.
- Your own colours and font, with `[theme.dark]`, `[theme.light]` and `font`.
- An app that you install or remove shows up or goes by itself.

### Faster and smaller

| | v0.6.6 | v0.7.0 |
|---|---|---|
| Hotkey to window, on Windows | 12.0 ms | 7.2 ms |
| Memory while hidden, on Windows | 9.9 MB | 7.6 MB |
| Work for a typed letter, with 300 apps | 56 µs | 8 µs |

### Good to know

- Apex now uses the network, for one thing: the icon of a website that a
  quicklink leads to. It asks that website once, and nobody else.
  `website_icons = false` turns it off.
- The [guide](docs/GUIDE.md) has every feature and setting.
