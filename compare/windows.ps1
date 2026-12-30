# Measures Apex, Switchblade and Raycast on Windows: see README.md.
#
# It installs all three, so it is for a machine that is thrown away. To measure
# a build of Apex instead of the latest release, set $env:APEX to its exe.
$ErrorActionPreference = 'Stop'
$ProgressPreference = 'SilentlyContinue'
$Rounds, $Opens = 3, 20

$out = "$PWD\target\compare"
New-Item -ItemType Directory -Force $out | Out-Null
Add-Type -AssemblyName System.Drawing, System.Windows.Forms, UIAutomationClient, UIAutomationTypes
Add-Type @'
using System; using System.Collections.Generic; using System.Diagnostics; using System.Linq; using System.Runtime.InteropServices; using System.Threading;
public static class Launcher {
    delegate bool Each(IntPtr window, IntPtr extra);
    struct Rect { public int Left, Top, Right, Bottom; }
    [StructLayout(LayoutKind.Sequential, CharSet = CharSet.Unicode)] struct Mode {
        [MarshalAs(UnmanagedType.ByValTStr, SizeConst = 32)] public string Device; public short Version, Driver, Size, Extra; public int Fields, X, Y, Turned, Fixed;
        public short Color, Duplex, YResolution, TrueType, Collate; [MarshalAs(UnmanagedType.ByValTStr, SizeConst = 32)] public string Form; public short Pixels;
        public int Bits, Width, Height, Flags, Hertz, A, B, C, D, E, F, G, H;
    }
    [DllImport("user32.dll", CharSet = CharSet.Unicode)] static extern bool EnumDisplaySettings(string device, int mode, ref Mode found);
    [DllImport("user32.dll", CharSet = CharSet.Unicode)] static extern int ChangeDisplaySettings(ref Mode mode, int flags);
    [DllImport("user32.dll")] static extern bool EnumWindows(Each each, IntPtr extra);
    [DllImport("user32.dll")] static extern bool IsWindowVisible(IntPtr window);
    [DllImport("user32.dll")] static extern uint GetWindowThreadProcessId(IntPtr window, out int pid);
    [DllImport("user32.dll")] static extern bool GetWindowRect(IntPtr window, out Rect rect);
    [DllImport("dwmapi.dll")] static extern int DwmGetWindowAttribute(IntPtr window, int what, out int value, int size);
    [DllImport("user32.dll")] static extern uint MapVirtualKey(uint key, uint to);
    [DllImport("user32.dll")] static extern void keybd_event(byte key, byte scan, uint flags, UIntPtr extra);
    [DllImport("user32.dll")] static extern void mouse_event(uint flags, int x, int y, uint data, UIntPtr extra);
    [DllImport("user32.dll")] static extern bool SetCursorPos(int x, int y);

    public static void Resize(int width, int height) {
        var mode = new Mode(); mode.Size = (short)Marshal.SizeOf(typeof(Mode));
        EnumDisplaySettings(null, -1, ref mode); mode.Width = width; mode.Height = height; mode.Fields = 0x180000;
        ChangeDisplaySettings(ref mode, 0);
    }

    /// Whether there is a window of these processes to see.
    static bool Up(HashSet<int> pids) {
        bool up = false;
        EnumWindows((window, _) => {
            int pid, cloaked; Rect r;
            GetWindowThreadProcessId(window, out pid);
            if (!pids.Contains(pid) || !IsWindowVisible(window)) return true;
            DwmGetWindowAttribute(window, 14, out cloaked, 4);
            GetWindowRect(window, out r);
            up = cloaked == 0 && r.Right - r.Left >= 400 && r.Bottom - r.Top >= 50 && r.Right > 0 && r.Bottom > 0;
            return !up;
        }, IntPtr.Zero);
        return up;
    }
    static double Wait(int limit, Func<bool> done) {
        var watch = Stopwatch.StartNew();
        while (!done()) { if (watch.ElapsedMilliseconds > limit) return -1; Thread.Sleep(0); }
        return watch.Elapsed.TotalMilliseconds;
    }
    public static void Press(params byte[] keys) {
        // With their places on a keyboard, which is what a web view goes by.
        foreach (byte key in keys) keybd_event(key, (byte)MapVirtualKey(key, 0), 0, UIntPtr.Zero);
        for (int i = keys.Length; i-- > 0;) keybd_event(keys[i], (byte)MapVirtualKey(keys[i], 0), 2, UIntPtr.Zero);
    }
    public static void Click(double x, double y) {
        SetCursorPos((int)x, (int)y); Thread.Sleep(80);
        mouse_event(2, 0, 0, 0, UIntPtr.Zero); mouse_event(4, 0, 0, 0, UIntPtr.Zero);
    }
    static void Close(HashSet<int> pids) {
        for (int i = 0; i < 4 && Up(pids); i++) { Press(0x1B); Wait(800, () => !Up(pids)); }
    }
    /// From the hotkey to a window, in ms, or -1.
    public static double Open(HashSet<int> pids, byte[] keys, bool type) {
        Close(pids);
        if (Up(pids)) return -1;
        Press(keys);
        double time = Wait(3000, () => Up(pids));
        Thread.Sleep(500);
        if (type) foreach (byte letter in new byte[] { 0x53, 0x45, 0x54 }) { Press(letter); Thread.Sleep(60); }
        Close(pids);
        Thread.Sleep(new Random().Next(500, 900));
        return time;
    }
}
'@

function Shot($name) {
    $size = [Windows.Forms.Screen]::PrimaryScreen.Bounds.Size
    $image = [Drawing.Bitmap]::new($size.Width, $size.Height)
    [Drawing.Graphics]::FromImage($image).CopyFromScreen(0, 0, 0, 0, $size)
    $image.Save("$out\$name.png")
}

# A program, and every process it started. One that is older than its parent is
# not its child: Windows gives the number of a process that has ended to another.
function Family($name) {
    $all = Get-CimInstance Win32_Process
    $born = @{}
    foreach ($p in $all) { if ($p.Name -like "$name*") { $born[$p.ProcessId] = $p.CreationDate } }
    do {
        $n = $born.Count
        foreach ($p in $all) {
            $parent = $born[$p.ParentProcessId]
            if ($parent -and $p.CreationDate -ge $parent) { $born[$p.ProcessId] = $p.CreationDate }
        }
    } while ($born.Count -ne $n)
    Get-Process -Id @($born.Keys) -ErrorAction SilentlyContinue
}
function Busy($name) { (Family $name | ForEach-Object { $_.TotalProcessorTime.TotalMilliseconds } | Measure-Object -Sum).Sum }
function Megabytes($path) { (Get-ChildItem $path -Recurse -File | Measure-Object Length -Sum).Sum / 1e6 }

# --- Install them -------------------------------------------------------------

[Launcher]::Resize(1920, 1080)

New-Item -ItemType Directory -Force "$env:APPDATA\apex", "$env:USERPROFILE\.config\switchblade" | Out-Null
$apex = $env:APEX
if (-not $apex) {
    Invoke-WebRequest https://github.com/geologyco/apex/releases/latest/download/apex-windows-x64.zip -OutFile "$out\apex.zip"
    Expand-Archive "$out\apex.zip" "$out\apex" -Force
    $apex = (Get-ChildItem "$out\apex" -Recurse -Filter apex.exe).FullName
}
gh release download -R anomalyco/switchblade -p '*windows-x64.zip' -O "$out\switchblade.zip" --clobber
Expand-Archive "$out\switchblade.zip" "$out\switchblade" -Force
$switchblade = (Get-ChildItem "$out\switchblade" -Recurse -Filter switchblade.exe).FullName
# Past its welcome, and with a hotkey that is free here.
[IO.File]::WriteAllText("$env:USERPROFILE\.config\switchblade\overrides.tsv", "# switchblade-overrides v2`nK`topt+space`nW`t1`n")
winget install --id 9PFXXSHC64H3 --source msstore --accept-package-agreements --accept-source-agreements --disable-interactivity | Out-Null
$package = Get-AppxPackage *raycast* | Select-Object -First 1
$entry = (Get-AppxPackageManifest $package).Package.Applications.Application.Id | Select-Object -First 1
$raycast = "shell:AppsFolder\$($package.PackageFamilyName)!$entry"

# Raycast's welcome: past each page by the button that sets nothing up, but for
# the hotkey. By itself that is the Windows key, which it takes from no script.
Start-Process $raycast; Start-Sleep 25
$automation = [Windows.Automation.AutomationElement]
$button = [Windows.Automation.PropertyCondition]::new($automation::ControlTypeProperty, [Windows.Automation.ControlType]::Button)
$any = [Windows.Automation.Condition]::TrueCondition
$names = 'Skip*', 'Maybe Later*', 'Get Started*', 'Continue*', 'Record New Hotkey*', 'Open Raycast*'
foreach ($page in 1..12) {
    $ids = @(Family Raycast | ForEach-Object Id)
    $buttons = $automation::RootElement.FindAll('Children', $any) | Where-Object { $_.Current.ProcessId -in $ids } |
        ForEach-Object { $_.FindAll('Descendants', $button) } | Where-Object { -not $_.Current.IsOffscreen }
    $next = @(foreach ($name in $names) { $buttons | Where-Object { $_.Current.Name -like $name } })[0]
    if (-not $next) { break }
    $at, $name = $next.Current.BoundingRectangle, $next.Current.Name
    [Launcher]::Click($at.X + $at.Width / 2, $at.Y + $at.Height / 2); Start-Sleep 3
    if ($name -like 'Record*') {
        [Launcher]::Press((0x12, 0x20)); Start-Sleep 2
        $names = $names -notlike 'Record*'
    }
}
Family Raycast | Stop-Process -Force; Start-Sleep 3

# --- Measure them -------------------------------------------------------------

$launchers = @(
    @{ Name = 'Apex'; Process = 'apex'; Keys = 0x11, 0x1B; Start = { Start-Process $apex }; Disk = (Get-Item $apex).Length / 1e6
       Version = if ($env:APEX) { git describe --tags --always } else { (gh release view -R geologyco/apex --json tagName | ConvertFrom-Json).tagName } }
    @{ Name = 'Switchblade'; Process = 'switchblade'; Keys = 0x12, 0x20; Start = { Start-Process $switchblade '--background' }; Disk = Megabytes "$out\switchblade"
       Version = (gh release view -R anomalyco/switchblade --json tagName | ConvertFrom-Json).tagName }
    @{ Name = 'Raycast'; Process = 'Raycast'; Keys = 0x12, 0x20; Start = { Start-Process $raycast }; Disk = Megabytes $package.InstallLocation; Version = $package.Version }
)
foreach ($l in $launchers) { $l.Times = @() }
foreach ($round in 1..$Rounds) {
    foreach ($l in $launchers) {
        & $l.Start; Start-Sleep 20
        $ids = [Collections.Generic.HashSet[int]]::new([int[]]@(Family $l.Process | ForEach-Object Id))
        # Now and then with a search, as a person would.
        foreach ($i in 1..$Opens) { $l.Times += [Launcher]::Open($ids, $l.Keys, $i % 5 -eq 0) }
        if ($round -eq $Rounds) {
            Start-Sleep 30
            $before = Busy $l.Process; Start-Sleep 180
            $l.Rest = ((Busy $l.Process) - $before) / 180000 * 100
            $family = Family $l.Process
            $l.Memory = ($family | Measure-Object PrivateMemorySize64 -Sum).Sum / 1e6
            $l.Processes = @($family).Count
            [Launcher]::Press($l.Keys); Start-Sleep 1; Shot $l.Name; [Launcher]::Press(0x1B); Start-Sleep 1
        }
        Family $l.Process | Stop-Process -Force; Start-Sleep 2
    }
}

$table = @('| | Version | Hotkey to window | 19 of 20 within | Memory while hidden | Processes | Processor at rest | On disk |', '|---|---|---|---|---|---|---|---|')
foreach ($l in $launchers) {
    $times = @($l.Times | Where-Object { $_ -ge 0 } | Sort-Object)
    if (-not $times) { throw "$($l.Name) did not open" }
    $table += '| {0} | {1} | {2:N1} ms | {3:N1} ms | {4:N1} MB | {5} | {6:N3} % | {7:N1} MB |' -f $l.Name, $l.Version,
        $times[[Math]::Floor($times.Count / 2)], $times[[Math]::Floor($times.Count * 19 / 20)], $l.Memory, $l.Processes, $l.Rest, $l.Disk
    "$($l.Name): $($times.Count) of $($l.Times.Count) opens: $(($times | ForEach-Object { '{0:N1}' -f $_ }) -join ' ')"
}
$table
if ($env:GITHUB_STEP_SUMMARY) { $table | Add-Content $env:GITHUB_STEP_SUMMARY }
