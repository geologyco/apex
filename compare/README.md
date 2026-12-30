# Apex, Switchblade and Raycast, measured

What the [website](https://geolo.gy/apex#compare) says of the three comes
from here. Each is installed the way its users get it, started hidden as it is
at login, and then measured from outside, by the same code for all:

- **Hotkey to window**: from sending the keys to when a window of it is on the
  screen. On Linux the desktop has the hotkey and runs a command for it, so there
  it is from that command to the window in a picture of the screen. Each is
  opened 60 times, in three rounds, every fifth time with a search. The number is
  the median.
- **Processor at rest**: how much of one processor it uses in three minutes, from
  30 seconds after its last use on.
- **Memory while hidden**: right after those, of all its processes and of those
  that the system runs only for it. Of what they have to themselves: what Activity
  Monitor says on macOS, and private memory elsewhere.
- **On disk**: what is installed.

## Results

**Windows** Server 2025 on GitHub’s `windows-2025`, with a screen of 1920 by 1080 and no graphics card. It ran twice there, so these are of 120 opens:

| | Version | Hotkey to window | 19 of 20 within | Memory while hidden | Processes | Processor at rest | On disk |
|---|---|---|---|---|---|---|---|
| Apex | 0.7.1 | 2.2 ms | 4.3 ms | 9.7 MB | 1 | 0.000 % | 1.1 MB |
| Switchblade | 0.1.16 | 12.2 ms | 42.1 ms | 170.9 MB | 1 | 0.013 % | 15.0 MB |
| Raycast | 2.18.1.0 | 4.2 ms | 6.1 ms | 403.5 MB | 10 | 0.482 % | 588.9 MB |

**macOS** 26 on GitHub’s `macos-26`, a virtual Mac with an M1:

| | Version | Hotkey to window | 19 of 20 within | Memory while hidden | Processes | Processor at rest | On disk |
|---|---|---|---|---|---|---|---|
| Apex | 0.7.1 | 24.7 ms | 38.0 ms | 19.5 MB | 1 | 0.001 % | 2.4 MB |
| Switchblade | 0.1.18 | 35.6 ms | 102.3 ms | 54.5 MB | 2 | 0.055 % | 15.9 MB |
| Raycast | 2.18.1.0 | 57.4 ms | 97.9 ms | 245.9 MB | 6 | 0.569 % | 295.5 MB |

**Linux** on a laptop with Intel graphics, in Sway without a screen:

| | Version | Command to pixels | 19 of 20 within | Memory while hidden | Processor at rest | On disk |
|---|---|---|---|---|---|---|
| Apex | 0.7.1 | 10.0 ms | 16.3 ms | 5.9 MB | 0.000 % | 1.5 MB |
| Switchblade | 0.1.16 | 30.2 ms | 94.9 ms | 45.8 MB | 0.007 % | 20.2 MB |

## What to know about them

- Raycast and Switchblade do more than Apex. Raycast has AI, notes, file search and
  a store with thousands of extensions; Switchblade searches files, snaps windows
  into place and has emoji, snippets and weather. These numbers are what a launcher
  costs, not what it can do.
- The fastest here means of these three. Nobody else was measured.
- GitHub's machines for Windows and Linux have no graphics card. Switchblade draws
  with one, and takes far more memory where the processor has to stand in for it:
  173 MB on GitHub's Linux against 46 MB on the laptop. So the numbers for
  Linux are the laptop's, and on a Windows PC with a graphics card Switchblade will
  take less than it says here.
- On Windows Apex and Raycast both open evenly. Of the first run's opens 19 of 20
  took Apex 5.5 ms at most and Raycast 5.0, of the second's 3.8 and 6.4. Switchblade
  took either about 3 ms or about 35, so its median there says little: it was 5.2 ms
  in the first run, 34.2 in the second, and 4.9 in a later one with its version
  0.1.18. The order of the three was the same each time.
- At first this page had Raycast at 5.1 % of a processor on the Mac. That was wrong:
  its version 2.16.2 takes that much, and updated itself during the run. What stands
  here now is of 2.18.1 throughout, and the script fails when a version changes.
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
