# Roadmap

Where Apex is going, and what decides it. What it does today is in the
[guide](docs/GUIDE.md), how it is built in the
[architecture](docs/ARCHITECTURE.md), and what each version brought in the
[changelog](CHANGELOG.md).

## Guiding principles

These drive every decision; when a feature conflicts with one, the feature loses.

1. **Ultra light.** A user who only launches apps pays only for the launcher.
   Disabled plugins are never constructed: no memory, no threads, no startup cost.
2. **Ultra fast.** Instant summon, instant results. Heavy work happens in a process
   that ends, and the hot path stays light on allocations. CI holds it to a budget.
3. **Native.** Win32 and Direct2D on Windows, AppKit and Core Graphics on macOS,
   Wayland, Cairo and Pango on Linux. No Electron, no webview, no runtime.
4. **Gradual.** Ship a great launcher first. Everything else arrives as opt-in
   plugins, one at a time.
5. **User-owned config.** Plain TOML, hand-editable, dotfiles-friendly. Apex never
   rewrites parts of the file it doesn't own.

## Next

In no order, and not promised:

- [ ] **Easier to install and update**: winget, Homebrew and the AUR, and an update
      from within Apex
- [ ] **Signed builds**: an installer for Windows (which also unlocks `uiAccess`, and
      so a hotkey over elevated windows without running as administrator), and an app
      that Apple has notarized
- [ ] **File search**, if it can be done without a second index that is always busy
- [ ] **A view of its own for a hotkey**: `apex clipboard` to open the clipboard
      history directly
- [ ] **Extensions that get the query as it is typed**, for searching something large
- [ ] **Input methods on Linux**, for Chinese, Japanese and others
- [ ] **v1.0**: the config and what an extension prints stay as they are from then on

## Non-goals

- Electron, webviews, or any bundled runtime
- Telemetry, or network calls in the core. The one use of the network is the icons
  of the websites that quicklinks lead to: fetched once by a helper that then ends,
  from those websites only, and off with `website_icons = false`
- Features that cost memory when switched off
