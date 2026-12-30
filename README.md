<p align="center">
  <img src="https://raw.githubusercontent.com/shivajreddy/apex/main/assets/icon.webp" width="104" alt="">
</p>

<h1 align="center">Apex</h1>

<p align="center">
  <b>Launch at the speed of thought</b><br>
  The fastest, lightest launcher for Windows, macOS and Linux, with everything built in.
</p>

<p align="center">
  <a href="https://shiva.computer/apex">Website</a> ·
  <a href="#install">Install</a> ·
  <a href="https://github.com/shivajreddy/apex/blob/main/docs/GUIDE.md">Guide</a> ·
  <a href="https://github.com/shivajreddy/apex/blob/main/CHANGELOG.md">What is new</a>
</p>

<p align="center">
  <picture>
    <source media="(prefers-color-scheme: light)" srcset="https://raw.githubusercontent.com/shivajreddy/apex/main/assets/apex-light.webp">
    <img src="https://raw.githubusercontent.com/shivajreddy/apex/main/assets/apex-dark.webp" width="720" alt="The Apex window: a search bar above a list of pinned apps, suggestions and commands.">
  </picture>
</p>

- **The fastest.** Its window is there 3 ms after the hotkey on Windows, sooner than
  Raycast's or Switchblade's on every system: [measured](#fast-and-light), with
  the code to check it. A typed letter takes it microseconds, and CI fails when
  anything gets slower.
- **The lightest.** One program of 1 to 2 MB, and 6 to 20 MB of memory while it
  waits. Raycast takes 220 MB or more.
- **Everything built in.** Apps, links, windows, clipboard, sums, scripts and
  extensions, with nothing to add and nothing to sign in to.
- **Native.** Win32 and Direct2D on Windows, AppKit and Core Graphics on macOS,
  Wayland and Cairo on Linux. No Electron, no web view, no runtime.
- **Yours.** One `config.toml` that it never rewrites behind your back. No account,
  no telemetry.

## What it does

| | |
|---|---|
| **Apps** | Every installed app by any part of its name. What you open often comes first. |
| **Quicklinks** | Links, folders and programs by a name of your own, with arguments typed right in the search bar. They are written as in Raycast, so yours copy straight over. |
| **Calculator** | `20% of 150`, `12.5 km in mi`, `0xff in bin`: answered as you type. |
| **Switch Windows** | Jump to an open window by its title. |
| **Clipboard history** | The last 100 texts you copied, in memory only. Off until you ask for it. |
| **Scripts** | Every script in a folder is a command. |
| **Extensions** | A script can also bring a list of its own, in any language. |
| **System** | Lock, sleep, restart, shut down, log out, empty the trash. |

`Ctrl+K` (`Cmd+K` on a Mac) shows what else can be done with a row: set an alias,
pin it to the top, hide it, copy its path. The
[guide](https://github.com/shivajreddy/apex/blob/main/docs/GUIDE.md) has it all.

## Install

### Windows 10 and 11

In PowerShell:

```powershell
irm https://shiva.computer/apex/install.ps1 | iex
```

Then press `Ctrl+Esc`. Apex asks for administrator rights once, so that its
hotkey also works while a window like Task Manager is in front. What you open
with it runs as you.

### macOS 11 and later

```sh
curl -fsSL https://shiva.computer/apex/install.sh | sh
```

Then press `Option+Space`. Apex is not signed by an Apple developer account, so
macOS blocks it when it is downloaded with a browser; with the line above it
does not.

### Linux, on Wayland

```sh
curl -fsSL https://shiva.computer/apex/install.sh | sh
```

Then bind a key to `~/.local/bin/apex` in your compositor: the guide has the
lines for [Hyprland and Sway](https://github.com/shivajreddy/apex/blob/main/docs/GUIDE.md#linux).
It needs `wlr-layer-shell`, which KDE Plasma, niri, labwc and others have too, and
GNOME does not.

### With cargo

```sh
cargo install --git https://github.com/shivajreddy/apex
```

On Linux this takes a C compiler and the headers of xkbcommon.

### Update

Run the same line again. On Windows it asks you to quit Apex, with `Apex: Quit`,
and then goes on by itself; on Linux pick `Apex: Restart` afterwards.

The line runs [`install.ps1`](https://github.com/shivajreddy/apex/blob/main/install.ps1)
or [`install.sh`](https://github.com/shivajreddy/apex/blob/main/install.sh), which
fetch the [latest release](https://github.com/shivajreddy/apex/releases/latest)
for your machine. Every file of it is built by GitHub from the tagged source, as
`gh attestation verify <file> -R shivajreddy/apex` confirms.

## Extend it

Any script can put a list of its own into Apex. This one lists the pull requests
of a project, and opens the one you pick:

```sh
#!/usr/bin/env bash
# apex: list
gh pr list -R shivajreddy/apex --json title,number,url \
  --jq '.[] | "\(.title)\t#\(.number)\t\(.url)"'
```

Save it in a script folder as `pull requests.sh`, and type `pull`. The guide says
[how it works](https://github.com/shivajreddy/apex/blob/main/docs/GUIDE.md#extensions).

## Fast and light

Next to other launchers, each installed the way its users get it and measured
from outside by the same code:

| | | Apex | Switchblade | Raycast |
|---|---|---|---|---|
| **Windows** | Hotkey to window | **3.4 ms** | 8.8 ms | 6.5 ms |
|  | Memory while hidden | **9.5 MB** | 172 MB | 396 MB |
|  | On disk | **1.1 MB** | 15 MB | 589 MB |
| **macOS** | Hotkey to window | **23 ms** | 34 ms | 54 ms |
|  | Memory while hidden | **20 MB** | 54 MB | 220 MB |
|  | On disk | **1.4 MB** | 15 MB | 296 MB |
| **Linux** | Key to window | **11 ms** | 28 ms | no version |
|  | Memory while hidden | **5.9 MB** | 48 MB |  |
|  | On disk | **1.5 MB** | 20 MB |  |

[How that was measured](https://github.com/shivajreddy/apex/tree/main/compare), and
how to do it yourself. What Apex itself has to do, by
[CI](https://github.com/shivajreddy/apex/actions/workflows/ci.yml) on GitHub's
virtual machines:

| | Windows | macOS | Linux |
|---|---|---|---|
| The program | 1.1 MB | 2.0 MB, for both chips | 1.5 MB |
| Memory while hidden, after using all of it | 10 MB | 22 MB | 6 MB |
| Work for a typed letter, with 1,000 apps | 14 µs | 19 µs | 11 µs |
| Work for a summon | 4 ms | 2 ms | 0.6 ms |

How that is done is in
[the architecture](https://github.com/shivajreddy/apex/blob/main/docs/ARCHITECTURE.md),
and what comes next in
[the roadmap](https://github.com/shivajreddy/apex/blob/main/ROADMAP.md).

## Build it

```sh
sudo pacman -S --needed base-devel libxkbcommon pango librsvg     # Arch
sudo apt install build-essential libxkbcommon-dev libpangocairo-1.0-0 librsvg2-2
sudo dnf install gcc libxkbcommon-devel pango librsvg2

cargo build --release
```

On Windows and macOS `cargo build --release` is all. Before a pull request:

```sh
cargo fmt
cargo clippy --all-targets -- -D warnings
cargo test
cargo test --release -- --ignored --nocapture budget
```

To release, raise the version in `Cargo.toml`, say what is new in `CHANGELOG.md`,
and push a tag such as `v0.7.0`.

A version written in [Blood](https://github.com/anomalyco/blood) is kept on the
`blood` branch.

## License

[MIT](https://github.com/shivajreddy/apex/blob/main/LICENSE)
