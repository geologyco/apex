# Guide

Everything Apex does and every setting it has. Where the systems differ, it
says so. On a Mac, read `Cmd` for each `Ctrl` in this page.

- [Keys](#keys)
- [Finding things](#finding-things): [aliases](#aliases), [pinning and hiding](#pinning-and-hiding), [source folders](#source-folders)
- [Quicklinks](#quicklinks)
- [Scripts](#scripts)
- [Extensions](#extensions)
- [Switch Windows](#switch-windows)
- [Clipboard history](#clipboard-history)
- [Calculator](#calculator)
- [System commands](#system-commands)
- [Apex's own commands](#apexs-own-commands)
- [Configuration](#configuration)
- [Files](#files)
- [Windows](#windows), [macOS](#macos), [Linux](#linux)
- [Known limits](#known-limits)

## Keys

| Key | |
|---|---|
| `Ctrl+Esc` on Windows, `Option+Space` on macOS | show or hide Apex. On Linux [the compositor](#linux) has the key |
| `Esc` | back a step, and then hide |
| `↑` `↓` `PageUp` `PageDown` | move through the list |
| `Enter` | open |
| `Ctrl+K` | everything else that can be done with the selected row |
| `Tab` `Shift+Tab` | to and between the fields of a quicklink's arguments, or of a form |
| `←` `→` `Home` `End` | move the caret; with `Ctrl` by a word, with `Shift` to select |
| `Ctrl+A` `Ctrl+X` `Ctrl+C` `Ctrl+V` | as anywhere |

On a Mac the caret moves as in every other app there: `Option` for a word,
`Cmd` for the ends.

The mouse works too: point at a row to select it, click to open, turn the wheel
or drag the scrollbar, click in the text to place the caret. A click elsewhere
hides Apex.

## Finding things

Type any part of a name. `vsc` finds Visual Studio Code, `sett` finds Settings.
What you open often and lately comes first.

With nothing typed, the list has what you pinned, then what you use most, then
everything there is.

### Aliases

`Ctrl+K` on a row, then **Set Alias…**, and type a short name. Typing that name
puts the row first. Apps, quicklinks, scripts, windows, clipboard history and
system commands can have one.

### Pinning and hiding

`Ctrl+K` also has **Pin to Top** and **Hide from Apex**. `Apex: Manage Hidden
Entries` lists what you hid, to bring it back.

`Apex: Sources & Commands` shows the whole picture: every app, quicklink, script
and command by where it comes from, each marked **On** or **Off**. `Enter` flips
one, and `Ctrl+K` has **Turn Off All** for the source it is of.

### Source folders

A portable app or a loose program is in no menu, so Apex does not know of it.
`Apex: Add Source Folder` takes a folder and lists what is in it: programs,
shortcuts and scripts, one level deep.

```toml
[sources]
1 = 'D:\PortableApps'
```

## Quicklinks

A quicklink opens a link, folder or program by name. Type `create quicklink` to
make one, or `Ctrl+K` on one to edit it.

One that leads to a website has that website's icon. Apex asks the website for
it once, through a helper that then ends, and asks nobody else. `website_icons =
false` turns this off, and then Apex uses the network for nothing.

A placeholder in the link makes the quicklink take an argument, typed right in
the search bar. Select the quicklink and press `Tab`, or type its alias and a
space:

```toml
[quicklinks.github]
name = 'Search GitHub'
link = 'https://github.com/search?q={argument name="query"}'
open_with = 'firefox'       # optional; the system's own choice otherwise
```

`Enter` with a required argument still empty puts the caret there instead.

Raycast's syntax works as written, so links copy straight across:

| Placeholder | |
|---|---|
| `{argument name="query"}` | an argument; two with one name share a field |
| `{argument}` | one without a name |
| `{argument name="lang" default="en"}` | optional: left empty, it is the default |
| `{argument name="repo" \| raw}` | as typed, not percent-encoded |
| `{query}` | short for `{argument name="query"}` |

A link takes up to three. `raw`, `percent-encode`, `trim`, `uppercase` and
`lowercase` chain after a `|`. Raycast's others, like `{clipboard}` or `{date}`,
become arguments of that name. Values are percent-encoded only in a URL.

A link that is a path may start with `~` and use `%NAME%` environment variables,
so one config can serve machines whose user folders differ.

`open_with` is a program, or on macOS and Linux also the name of an app:
`'Google Chrome'`.

Write links in `'single quotes'`: they keep a `\` and Raycast's double quotes as
they are.

## Scripts

Every script in a script folder is a command: put `flush dns.sh` in one, and
typing `flush` finds it.

```toml
[scripts]
1 = '~/scripts'
2 = 'D:\tools\scripts'
```

With no `[scripts]` section Apex looks in `~/dotfiles/<system>/scripts/apex`,
where `<system>` is `windows`, `macos` or `linux`. Listing any replaces that. A
folder that this machine does not have is skipped, so one list can serve
several. Folders are read one level deep, at the start and on `Apex: Reload`.

| Script | Windows runs it with | macOS and Linux with |
|---|---|---|
| `.ps1` | PowerShell 7, else Windows PowerShell | `pwsh` |
| `.sh` | Git Bash, never WSL's | `bash` |
| `.py` `.pyw` | `py`, else `python` | `python3` |
| `.bat` `.cmd` | `cmd` | |

A script runs from its own folder, as you, with no window and no input. `Ctrl+K`
has **Run in Terminal**, to see what it says, and **Run as Administrator**.

For one that takes arguments, or should always show its window, make a quicklink
to it:

```toml
[quicklinks.deploy]
name = 'Deploy'
link = '~/scripts/deploy.sh --env {argument name="env" default="staging"}'
window = 'keep'
```

What follows the path is its arguments, split as on a command line. A value that
is typed in stays a single one, spaces and all. With `open_with` set, that
program opens the script instead of running it. `window` is one of:

| `window` | |
|---|---|
| `hidden` | none, which is what you get without it |
| `keep` | a terminal that stays open afterwards |
| `close` | a terminal that closes when the script ends |

## Extensions

A script with the line `apex: list` in a comment near its top is an extension.
It opens a list of what it prints, a row to a line, with a tab between title,
subtitle and value:

```sh
#!/usr/bin/env bash
# apex: list
gh pr list --json title,number,url \
  --jq '.[] | "\(.title)\t#\(.number)\t\(.url)"'
```

`Enter` opens a value that is a link, and runs the script again with any other
value as its argument. Without a value, the title is the value. So one script can
list things and act on the one you pick:

```python
# apex: list
import subprocess, sys

if len(sys.argv) > 1:
    subprocess.run(["docker", "restart", sys.argv[1]])
else:
    names = "{{.Names}}\t{{.Status}}\t{{.ID}}"
    subprocess.run(["docker", "ps", "--format", names])
```

Any language Apex runs scripts in will do. It runs only when you open it, in a
process of its own, and Apex reads at most 1 MB of what it prints.

## Switch Windows

`Switch Windows` lists the open windows, to jump to one by its title or app. The
one before the current comes first, so opening it and pressing `Enter` goes back
and forth. An alias makes that quick.

On macOS it asks once for the Accessibility permission. Without that it lists
apps instead of windows. On Linux the compositor has to offer
`wlr-foreign-toplevel-management`, as Hyprland, Sway, niri and labwc do. KDE
does not, so the list stays empty there.

## Clipboard history

`Clipboard History` lists the last 100 texts that were copied. `Enter` copies one
again.

It keeps what other programs copy, so it is off until you turn it on, in `Apex:
Settings` or with `clipboard = true` under `[plugins]`. It is only ever in
memory: quitting Apex forgets it. What a password manager marks as secret is
left out.

## Calculator

Type a sum, and the answer is the first row. `Enter` copies it.

| | |
|---|---|
| `12 * (3 + 4)^2` | `588` |
| `1,250 + 8%` | `1,350` |
| `20% of 150` | `30` |
| `12.5 km in mi` | `7.76713990297 mi` |
| `5 ft 3 in in cm` | `160.02 cm` |
| `72 f in c` | `22.2222222222 °C` |
| `0xff in bin` | `0b11111111` |
| `sqrt(2)`, `sin(30 deg)`, `10!`, `17 mod 5` | |

It knows units of length, mass, volume, time, data, speed, area, angle, power and
temperature.

## System commands

`Lock Screen`, `Sleep`, `Log Out`, `Restart`, `Shut Down` and `Empty Trash`. Those
that close or delete something ask first.

## Apex's own commands

Type `apex` to list them. Each is also found by its own word, and some by others:
`startup` finds Toggle Start at Login.

| Command | |
|---|---|
| `Apex: Settings` | the common settings, each changed by `Enter` and in effect at once |
| `Apex: Reload` | read apps, scripts and the config again |
| `Apex: Open Config` · `Open Config Folder` | |
| `Apex: Add Source Folder` · `Manage Source Folders` | |
| `Apex: Sources & Commands` · `Manage Hidden Entries` | |
| `Apex: Toggle Start at Login` | |
| `Apex: Toggle Tray Icon` | on Windows. On macOS it is `Toggle Menu Bar Icon` |
| `Apex: Clear Launch History` | forget what you open often |
| `Apex: Restart` · `Quit` | |

## Configuration

`config.toml` is made at the first start, with a comment on every setting. `Apex:
Settings` changes the common ones for you, and `Apex: Reload` picks up what you
change by hand. Apex only touches the lines it has to and keeps your comments, so
the file can live in your dotfiles.

```toml
[general]
start_on_startup = true  # on Windows it is on unless you say otherwise
tray_icon = true         # Windows and macOS
start_menu = true        # Windows
website_icons = true

[appearance]
backdrop = "acrylic"     # blur what is behind the window; "none" for solid
theme = "system"         # or "dark", "light"
opacity = 0.5            # how strong the tint over the blur is, 0.0 to 1.0
animation = false        # fade in
font = "Inter"           # the system's own, unless you name one

[hotkey]                 # Windows and macOS
modifiers = "ctrl"       # ctrl, alt, shift, win / cmd, option; or "none"
key = "space"            # a-z, 0-9, f1-f24, space, escape, tab, grave, enter

[plugins]                # one that is off takes no memory and no time
search = true
quicklinks = true
scripts = true
windows = true
clipboard = false
system = true
calculator = true
commands = true

[theme.dark]             # and [theme.light]
background = '#1a1b26'
text = '#c0caf5'
dim = '#565f89'
highlight = '#7aa2f740'  # behind the selected row, with how solid it is
panel = '#24283b'
border = '#ffffff1f'
badge = '#ffffff21'
selection = '#7aa2f773'
scrollbar = '#ffffff80'
```

## Files

| | Windows | macOS and Linux |
|---|---|---|
| `config.toml` | `%APPDATA%\apex` | `~/.config/apex` |
| history, apps, website icons | `%LOCALAPPDATA%\apex` | `~/.local/state/apex` |

The second folder can be deleted at any time: Apex makes it anew.

## Windows

Apex asks for administrator rights at its first start. While an elevated window
like Task Manager has the focus, Windows hides the keyboard from every program
that is not elevated, so without them the hotkey would not work there.

- Starting at sign-in goes through a scheduled task, so there is no prompt after
  the first. `start_on_startup = false` removes it.
- What you open runs as you, not as administrator: Apex hands it to the desktop.
  `Ctrl+K` has **Run as Administrator** for when you want that, except for Store
  apps, which cannot be.

`Ctrl+Esc` belongs to the Start menu. Apex takes it with a keyboard hook, and the
Windows key still opens Start. If the hotkey is unreliable, another program with a
hook of its own - a tiling window manager, a remapper - gets it first. A chord
that nothing else wants solves that:

```toml
[hotkey]
modifiers = "ctrl"
key = "space"
```

Tell a tiling window manager to leave Apex alone. In GlazeWM, that is a
`window_rules` `ignore` on `window_process: 'apex'`.

The blur needs Windows 11 22H2 for its best look, and "Transparency effects"
turned on in Windows' settings.

## macOS

Apex runs on macOS 11 and later. It is not signed by an Apple developer account.
Installed as in the [README](../README.md#install) it opens without questions. If
you download it with a browser instead, macOS blocks the first start: allow
it in System Settings, under Privacy & Security.

- It is in the menu bar, not in the Dock.
- The first restart, log out or emptied trash has macOS ask whether Apex may
  control System Events or Finder.
- An update counts as another program, so the Accessibility permission for
  [Switch Windows](#switch-windows) has to be given again.
- `Option+Space` types a hard space in other apps. If you need that, choose
  another `[hotkey]`.

## Linux

Apex needs a Wayland compositor with `wlr-layer-shell`. It is tested on Hyprland
and Sway; KDE Plasma 6, niri and labwc have it too. GNOME does not.

`apex daemon` starts it out of sight. `apex` shows or hides it, and starts it if
it is not running. Wayland gives programs no global hotkeys, so the compositor
binds one to `apex`, and does the blur. In Hyprland's `hyprland.lua`:

```lua
hl.on("hyprland.start", function() hl.exec_cmd("~/.local/bin/apex daemon") end)
hl.bind("ALT + Space", hl.dsp.exec_cmd("~/.local/bin/apex"))
hl.layer_rule({ match = { namespace = "^apex$" }, blur = true, ignore_alpha = 0.1, no_anim = true })
```

In Sway, which has no blur (set `backdrop = "none"`, or a higher `opacity`):

```
exec ~/.local/bin/apex daemon
bindsym Mod1+space exec ~/.local/bin/apex
```

- `start_on_startup` writes `~/.config/autostart/apex.desktop`, which desktops go
  by but Hyprland and Sway do not.
- A terminal is `$TERMINAL`, or the first one found.
- **Run as Administrator** goes through `pkexec`.
- Clipboard history needs `ext-data-control` or `wlr-data-control`, which all of
  these have.

## Known limits

- An alias of an app may not work on another Windows machine, since Windows names
  many apps differently on each.
- On Linux, input methods, as for Chinese or Japanese, do not work yet, and in
  Sway up to 1.12 a click elsewhere does not hide Apex.
- On Windows, clipboard history begins with what is copied after Apex starts.
