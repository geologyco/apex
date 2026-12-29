# Starts apex on this desktop, summons it by its hotkey and uses it, with a
# picture of each step in target\smoke. Fails unless a script it is told to run
# has run.
$ErrorActionPreference = 'Stop'

$out = "$PWD\target\smoke"
New-Item -ItemType Directory -Force "$out\scripts", "$env:APPDATA\apex" | Out-Null
Set-Content "$out\scripts\leave a mark.ps1" "Set-Content '$out\ran.txt' 'ran'"
Set-Content "$out\scripts\pull requests.ps1" @'
# apex: list
"Draw only what changed`t#41 by ada`thttps://example.com/41"
"Keep icons on disk`t#38 by lin`thttps://example.com/38"
"Ask before restarting`t#35 by sam`thttps://example.com/35"
'@
Set-Content "$env:APPDATA\apex\config.toml" @"
[general]
start_on_startup = false
[plugins]
clipboard = true
[scripts]
1 = '$out\scripts'
"@

Add-Type -AssemblyName System.Drawing, System.Windows.Forms
Add-Type @'
using System;
using System.Runtime.InteropServices;
using System.Threading;
public static class Keys {
    [DllImport("user32.dll")]
    static extern void keybd_event(byte key, byte scan, uint flags, UIntPtr extra);
    [DllImport("user32.dll", CharSet = CharSet.Unicode)]
    static extern short VkKeyScan(char c);
    public static void Press(params byte[] keys) {
        foreach (byte key in keys) keybd_event(key, 0, 0, UIntPtr.Zero);
        for (int i = keys.Length; i-- > 0;) keybd_event(keys[i], 0, 2, UIntPtr.Zero);
        Thread.Sleep(15);
    }
    public static void Write(string text) {
        foreach (char c in text) {
            short key = VkKeyScan(c);
            if ((key & 0x100) != 0) Press(0x10, (byte)key); else Press((byte)key);
        }
    }
}
'@
function Shot($name) {
    Start-Sleep -Milliseconds 500
    $size = [Windows.Forms.Screen]::PrimaryScreen.Bounds.Size
    $image = [Drawing.Bitmap]::new($size.Width, $size.Height)
    [Drawing.Graphics]::FromImage($image).CopyFromScreen(0, 0, 0, 0, $size)
    $image.Save("$out\$name.png")
}
# Ctrl+Esc, Enter and Esc.
function Summon { [Keys]::Press(0x11, 0x1B); Start-Sleep -Milliseconds 700 }
function Enter { [Keys]::Press(0x0D); Start-Sleep -Milliseconds 300 }
function Escape { [Keys]::Press(0x1B); Start-Sleep -Milliseconds 300 }
function Write-Keys($text) { [Keys]::Write($text); Start-Sleep -Milliseconds 300 }

Start-Process notepad
Set-Clipboard 'cargo test --release'
$apex = Start-Process "$PWD\target\release\apex.exe" -PassThru
$index = "$env:LOCALAPPDATA\apex\index.bin"
for ($i = 0; $i -lt 300 -and -not (Test-Path $index); $i++) { Start-Sleep -Milliseconds 200 }

Summon; Shot summoned
Write-Keys '12.5 km in mi'; Shot calculator; Escape
Summon; Write-Keys 'pull'; Enter; Start-Sleep 2; Shot extension; Escape; Escape
Set-Clipboard 'git push --force-with-lease'
Summon; Write-Keys 'clipboard h'; Enter; Shot clipboard; Escape; Escape
Summon; Write-Keys 'switch w'; Enter; Shot windows; Escape; Escape
Summon; Write-Keys 'settings'; Enter; Shot settings; Escape; Escape

$apex.Refresh()
if ($apex.HasExited) { throw "apex ended with $($apex.ExitCode)" }
$summary = @(
    '```text'
    'private {0:N1} MB' -f ($apex.PrivateMemorySize64 / 1MB)
    'binary  {0:N2} MB' -f ((Get-Item "$PWD\target\release\apex.exe").Length / 1e6)
    '```'
)
$summary
if ($env:GITHUB_STEP_SUMMARY) { $summary | Add-Content $env:GITHUB_STEP_SUMMARY }

Summon; Write-Keys 'leave a'; Enter; Start-Sleep 4
if (-not (Test-Path "$out\ran.txt")) { throw 'the script did not run' }
Stop-Process $apex
