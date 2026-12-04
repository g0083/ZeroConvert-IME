param(
    [Parameter(Mandatory = $true)]
    [string]$Label,
    [Parameter(Mandatory = $true)]
    [string]$OutPath
)
$ErrorActionPreference = 'Stop'
[Console]::OutputEncoding = [System.Text.Encoding]::UTF8

Add-Type -AssemblyName UIAutomationClient
Add-Type -TypeDefinition @"
using System;
using System.Runtime.InteropServices;
public static class AbImeKeys {
    [StructLayout(LayoutKind.Sequential)]
    public struct KEYBDINPUT {
        public ushort wVk;
        public ushort wScan;
        public uint dwFlags;
        public uint time;
        public IntPtr dwExtraInfo;
    }
    [StructLayout(LayoutKind.Explicit, Size = 40)]
    public struct INPUT {
        [FieldOffset(0)] public uint type;
        [FieldOffset(8)] public KEYBDINPUT ki;
    }
    [DllImport("user32.dll")] public static extern uint SendInput(uint n, INPUT[] inputs, int size);
    [DllImport("user32.dll")] public static extern bool SetForegroundWindow(IntPtr h);
    [DllImport("user32.dll")] public static extern bool ShowWindow(IntPtr h, int cmd);
    [DllImport("user32.dll")] public static extern IntPtr GetForegroundWindow(); [DllImport("user32.dll")] public static extern bool BringWindowToTop(IntPtr h); [DllImport("user32.dll")] public static extern uint GetWindowThreadProcessId(IntPtr h, out uint pid); [DllImport("kernel32.dll")] public static extern uint GetCurrentThreadId(); [DllImport("user32.dll")] public static extern bool AttachThreadInput(uint a, uint b, bool attach); public static bool Activate(IntPtr hwnd) { uint fpid; IntPtr fg = GetForegroundWindow(); uint curT = GetCurrentThreadId(); uint fgT = GetWindowThreadProcessId(fg, out fpid); ShowWindow(hwnd, 9); bool att = fgT != 0 && fgT != curT && AttachThreadInput(curT, fgT, true); try { BringWindowToTop(hwnd); SetForegroundWindow(hwnd); } finally { if (att) AttachThreadInput(curT, fgT, false); } return GetForegroundWindow() == hwnd; }

    const uint KEYEVENTF_KEYUP = 0x0002;
    const uint KEYEVENTF_EXTENDEDKEY = 0x0001;

    static void SendOne(ushort vk, bool up, bool ext) {
        var arr = new INPUT[1];
        arr[0].type = 1;
        arr[0].ki.wVk = vk;
        uint flags = 0;
        if (ext) flags |= KEYEVENTF_EXTENDEDKEY;
        if (up) flags |= KEYEVENTF_KEYUP;
        arr[0].ki.dwFlags = flags;
        SendInput(1, arr, Marshal.SizeOf(typeof(INPUT)));
    }

    public static void Key(ushort vk, int downMs, int afterMs, bool ext) {
        SendOne(vk, false, ext);
        if (downMs > 0) System.Threading.Thread.Sleep(downMs);
        SendOne(vk, true, ext);
        if (afterMs > 0) System.Threading.Thread.Sleep(afterMs);
    }

    public static void Shifted(ushort vk, int downMs, int afterMs) {
        SendOne(0x10, false, false);
        System.Threading.Thread.Sleep(15);
        Key(vk, downMs, afterMs, false);
        SendOne(0x10, true, false);
        System.Threading.Thread.Sleep(15);
    }

    public static void CtrlKey(ushort vk) {
        SendOne(0x11, false, false);
        System.Threading.Thread.Sleep(15);
        Key(vk, 20, 30, false);
        SendOne(0x11, true, false);
        System.Threading.Thread.Sleep(15);
    }
}
"@

function Read-NotepadText($hwnd) {
    $el = [System.Windows.Automation.AutomationElement]::FromHandle($hwnd)
    $cond = New-Object System.Windows.Automation.PropertyCondition(
        [System.Windows.Automation.AutomationElement]::ControlTypeProperty,
        [System.Windows.Automation.ControlType]::Document
    )
    $doc = $el.FindFirst([System.Windows.Automation.TreeScope]::Descendants, $cond)
    if ($doc) {
        $pat = $null
        if ($doc.TryGetCurrentPattern([System.Windows.Automation.TextPattern]::Pattern, [ref]$pat)) {
            return $pat.DocumentRange.GetText(-1).Trim()
        }
    }
    return ""
}

function Clear-Notepad($hwnd) {
    [AbImeKeys]::Key(0x0D, 15, 60, $false)
    [AbImeKeys]::Key(0x1B, 15, 60, $false)
    [AbImeKeys]::CtrlKey(0x41)
    Start-Sleep -Milliseconds 80
    [AbImeKeys]::Key(0x08, 20, 80, $false)
    Start-Sleep -Milliseconds 120
}

function Type-LowerString([string]$text, [int]$downMs = 20, [int]$afterMs = 30) {
    foreach ($ch in $text.ToCharArray()) {
        $vk = [uint16][char]::ToUpperInvariant($ch)
        [AbImeKeys]::Key($vk, $downMs, $afterMs, $false)
    }
}

function Type-UpperChar([char]$ch, [int]$downMs = 20, [int]$afterMs = 30) {
    $vk = [uint16][char]::ToUpperInvariant($ch)
    [AbImeKeys]::Shifted($vk, $downMs, $afterMs)
}

function Wait-CommitText($hwnd, [int]$timeoutMs = 1500) {
    $sw = [System.Diagnostics.Stopwatch]::StartNew()
    $last = ""
    $stableTicks = 0
    while ($sw.ElapsedMilliseconds -lt $timeoutMs) {
        $cur = Read-NotepadText $hwnd
        if ($cur.Length -gt 0 -and $cur -eq $last) {
            $stableTicks++
            if ($stableTicks -ge 3) {
                return @{ Text = $cur; ElapsedMs = $sw.Elapsed.TotalMilliseconds }
            }
        } else {
            $last = $cur
            $stableTicks = 0
        }
        Start-Sleep -Milliseconds 25
    }
    return @{ Text = $last; ElapsedMs = $sw.Elapsed.TotalMilliseconds }
}

# Close stale Notepad instances so we load the current TSF DLL cleanly
Get-Process notepad -ErrorAction SilentlyContinue | Stop-Process -Force -ErrorAction SilentlyContinue
Start-Sleep -Milliseconds 300
Start-Process notepad.exe
Start-Sleep -Milliseconds 1400
$note = Get-Process notepad | Where-Object { $_.MainWindowHandle -ne 0 } | Select-Object -First 1
if (-not $note) { throw "Notepad did not open" }
$hwnd = $note.MainWindowHandle
[void][AbImeKeys]::Activate($hwnd)
[void][AbImeKeys]::SetForegroundWindow($hwnd)
Start-Sleep -Milliseconds 500

# Ensure ZeroCon IME is active in Kana mode
Clear-Notepad $hwnd
Type-LowerString "a" 25 40
Start-Sleep -Milliseconds 150
[AbImeKeys]::Key(0x0D, 25, 100, $false)
$probe = (Wait-CommitText $hwnd 800).Text
if ($probe -ne ([string][char]0x3042)) {
    Clear-Notepad $hwnd
    [AbImeKeys]::Key(0xF3, 25, 250, $false)
    Type-LowerString "a" 25 40
    Start-Sleep -Milliseconds 150
    [AbImeKeys]::Key(0x0D, 25, 100, $false)
    $probe = (Wait-CommitText $hwnd 800).Text
    if ($probe -ne ([string][char]0x3042)) {
        Clear-Notepad $hwnd
        [AbImeKeys]::CtrlKey(0x20)
        Start-Sleep -Milliseconds 250
        Type-LowerString "a" 25 40
        Start-Sleep -Milliseconds 150
        [AbImeKeys]::Key(0x0D, 25, 100, $false)
        $probe = (Wait-CommitText $hwnd 800).Text
    }
}
if ($probe -ne ([string][char]0x3042)) {
    $note | Stop-Process -Force -ErrorAction SilentlyContinue
    throw "ZeroCon IME did not enter Kana mode (probe=$probe)"
}

# Warmup neural model
Clear-Notepad $hwnd
Type-LowerString "nihongotesuto" 20 30
Start-Sleep -Milliseconds 400
[AbImeKeys]::Key(0x0D, 20, 80, $false)
$null = Wait-CommitText $hwnd 1200

$cases = @(
    @{ Name = "basic_sentence"; Keys = 17; Run = {
        Type-LowerString "kyouhaiitenkidesu" 18 28
        Start-Sleep -Milliseconds 250
    }},
    @{ Name = "long_sentence"; Keys = 32; Run = {
        Type-LowerString "watasihanihongowonyuuryokusimasu" 18 28
        Start-Sleep -Milliseconds 300
    }},
    @{ Name = "terminal_n_single_direct"; Keys = 3; Run = {
        Type-LowerString "an" 18 28
        Type-UpperChar 'A' 18 28
        Start-Sleep -Milliseconds 250
    }},
    @{ Name = "terminal_n_double_direct"; Keys = 16; Run = {
        Type-LowerString "ann" 18 28
        Type-UpperChar 'A' 18 28
        Type-LowerString "wosaiyousuru" 18 28
        Start-Sleep -Milliseconds 300
    }},
    @{ Name = "terminal_n_single_long"; Keys = 15; Run = {
        Type-LowerString "an" 18 28
        Type-UpperChar 'A' 18 28
        Type-LowerString "wosaiyousuru" 18 28
        Start-Sleep -Milliseconds 300
    }},
    @{ Name = "consecutive_uppercase"; Keys = 8; Run = {
        Type-LowerString "ann" 18 28
        Type-UpperChar 'A' 18 28
        Type-UpperChar 'B' 18 28
        Type-UpperChar 'C' 18 28
        Type-LowerString "no" 18 28
        Start-Sleep -Milliseconds 250
    }},
    @{ Name = "mid_cursor_insert"; Keys = 10; Run = {
        Type-LowerString "nihongo" 18 28
        Start-Sleep -Milliseconds 150
        [AbImeKeys]::Key(0x25, 20, 60, $true)
        [AbImeKeys]::Key(0x25, 20, 60, $true)
        Type-UpperChar 'X' 18 28
        Start-Sleep -Milliseconds 250
    }},
    @{ Name = "mid_cursor_backspace"; Keys = 10; Run = {
        Type-LowerString "nihongo" 18 28
        Start-Sleep -Milliseconds 150
        [AbImeKeys]::Key(0x25, 20, 60, $true)
        [AbImeKeys]::Key(0x25, 20, 60, $true)
        [AbImeKeys]::Key(0x08, 20, 60, $false)
        Start-Sleep -Milliseconds 250
    }},
    @{ Name = "mid_cursor_delete"; Keys = 10; Run = {
        Type-LowerString "nihongo" 18 28
        Start-Sleep -Milliseconds 150
        [AbImeKeys]::Key(0x25, 20, 60, $true)
        [AbImeKeys]::Key(0x25, 20, 60, $true)
        [AbImeKeys]::Key(0x2E, 20, 60, $true)
        Start-Sleep -Milliseconds 250
    }},
    @{ Name = "repeated_backspace"; Keys = 22; Run = {
        Type-LowerString "kyouhaiitenkidesu" 18 28
        Start-Sleep -Milliseconds 200
        for ($i = 0; $i -lt 5; $i++) { [AbImeKeys]::Key(0x08, 18, 45, $false) }
        Start-Sleep -Milliseconds 250
    }},
    @{ Name = "typo_and_escape"; Keys = 7; Run = {
        Type-LowerString "uresui" 18 28
        Start-Sleep -Milliseconds 450
        [AbImeKeys]::Key(0x1B, 20, 120, $false)
        Start-Sleep -Milliseconds 250
    }},
    @{ Name = "rapid_burst"; Keys = 25; Run = {
        Type-LowerString "aiueokakikukekosasisuseso" 8 10
        Start-Sleep -Milliseconds 250
    }}
)

$results = New-Object System.Collections.Generic.List[object]
foreach ($c in $cases) {
    Clear-Notepad $hwnd
    $totalSw = [System.Diagnostics.Stopwatch]::StartNew()
    & $c.Run
    $typingMs = $totalSw.Elapsed.TotalMilliseconds
    $commitSw = [System.Diagnostics.Stopwatch]::StartNew()
    [AbImeKeys]::Key(0x0D, 18, 30, $false)
    $wait = Wait-CommitText $hwnd 1500
    $commitMs = $commitSw.Elapsed.TotalMilliseconds
    $totalMs = $totalSw.Elapsed.TotalMilliseconds
    $results.Add([pscustomobject]@{
        name = $c.Name
        keys = $c.Keys
        output = $wait.Text
        typing_ms = [math]::Round($typingMs, 1)
        commit_ms = [math]::Round($commitMs, 1)
        total_ms = [math]::Round($totalMs, 1)
    })
    Write-Output ("{0,-26} | total={1,6:F1}ms commit={2,5:F1}ms | {3}" -f $c.Name, $totalMs, $commitMs, $wait.Text)
}

Clear-Notepad $hwnd
$note | Stop-Process -Force -ErrorAction SilentlyContinue

$dir = Split-Path -Parent $OutPath
if ($dir) { New-Item -ItemType Directory -Force -Path $dir | Out-Null }
$payload = [pscustomobject]@{
    label = $Label
    timestamp = (Get-Date).ToString("o")
    results = $results
}
$payload | ConvertTo-Json -Depth 5 | Set-Content -Path $OutPath -Encoding UTF8
Write-Output "Saved: $OutPath"


