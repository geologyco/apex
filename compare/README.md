# Apex, Switchblade and Raycast, measured

What the [website](https://shiva.computer/apex#compare) says of the three comes
from here. Each is installed the way its users get it, started hidden as it is
at login, and then measured from outside, by the same code for all:

- **Hotkey to window**: from sending the keys to when a window of it is on the
  screen. On Linux the desktop has the hotkey and runs a command for it, so there
  it is from that command to the window in a picture of the screen. Each is
  opened 60 times, in three rounds, every fifth time with a search. The number is
  the median.
- **Memory while hidden**: 30 seconds after its last use, of all its processes
  and of those that the system runs only for it. Of what they have to themselves:
  what Activity Monitor says on macOS, and private memory elsewhere.
- **Processor at rest**: how much of one processor it uses in the three minutes
  after that.
- **On disk**: what is installed.

## Results

**Windows** Server 2025 on GitHub’s `windows-2025`, with a screen of 1920 by 1080 and no graphics card:

| | Version | Hotkey to window | 19 of 20 within | Memory while hidden | Processes | Processor at rest | On disk |
|---|---|---|---|---|---|---|---|
| Apex | 0.7.1, before its release | 3.4 ms | 5.3 ms | 9.5 MB | 1 | 0.000 % | 1.1 MB |
| Switchblade | v0.1.15 | 8.8 ms | 74.5 ms | 171.8 MB | 1 | 0.000 % | 14.9 MB |
| Raycast | 2.18.1.0 | 6.5 ms | 42.5 ms | 395.5 MB | 10 | 0.720 % | 588.9 MB |

**macOS** 26 on GitHub’s `macos-26`, a virtual Mac with an M1:

| | Version | Hotkey to window | 19 of 20 within | Memory while hidden | Processes | Processor at rest | On disk |
|---|---|---|---|---|---|---|---|
| Apex | 0.7.1, before its release | 23.1 ms | 32.4 ms | 19.5 MB | 1 | 0.004 % | 1.4 MB |
| Switchblade | 0.1.15 | 34.1 ms | 307.7 ms | 54.1 MB | 2 | 0.063 % | 14.6 MB |
| Raycast | 2.18.1.0 | 53.5 ms | 93.5 ms | 219.9 MB | 6 | 3.725 % | 295.5 MB |

**Linux** on a laptop with Intel graphics, in Sway without a screen:

| | Version | Command to pixels | 19 of 20 within | Memory while hidden | Processor at rest | On disk |
|---|---|---|---|---|---|---|
| Apex | 0.7.1, before its release | 10.6 ms | 15.4 ms | 5.9 MB | 0.000 % | 1.5 MB |
| Switchblade | v0.1.15 | 27.8 ms | 59.9 ms | 47.9 MB | 0.009 % | 20.1 MB |

## What to know about them

- Raycast and Switchblade do more than Apex. Raycast has AI, notes, file search and
  a store with thousands of extensions; Switchblade searches files, snaps windows
  into place and has emoji, snippets and weather. These numbers are what a launcher
  costs, not what it can do.
- The fastest here means of these three. Nobody else was measured.
- GitHub's machines for Windows and Linux have no graphics card. Switchblade draws
  with one, and takes far more memory where the processor has to stand in for it:
  173 MB on GitHub's Linux against 48 MB on the laptop. So the numbers for
  Linux are the laptop's, and on a Windows PC with a graphics card Switchblade will
  take less than it says here.
- A Mac shows a new window with the next picture of its screen, 60 times a second
  on this one. Much of its times is waiting for that, for all three.
- All of them were new on these machines. One that has been on yours for a while may
  have less left to do in the background, Raycast in particular.
- Raycast has no version for Linux. On Windows it opens with the Windows key by
  itself, and here with Alt+Space. On a Mac it also puts Node.js into the library
  folder, which is not in its size.

## Measure it yourself

`Compare` under [Actions](../.github/workflows/compare.yml) runs all of it on
GitHub's machines, against the latest release of each. On a machine of your own
it takes one of these, from the root of the repository. They install all of the
launchers and press keys for a while, so take one that you can throw away.

```sh
bash compare/macos.sh
bash compare/linux.sh
./compare/windows.ps1
```
