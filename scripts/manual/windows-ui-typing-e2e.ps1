param(
    [string]$CorpusPath = "",
    [string]$CaseFilter = "",
    [int]$KeyDelayMs = 28,
    [ValidateSet("fixed", "burst", "human", "mid_flight_cancel", "all")]
    [string]$SpeedProfile = "human",
    [int]$Seed = 20261206,
    [int]$Repeat = 1,
    [switch]$DisableLearning,
    [string]$OutPath = ""
)

$ErrorActionPreference = 'Stop'
[Console]::OutputEncoding = [System.Text.Encoding]::UTF8

$repoRoot = (Resolve-Path (Join-Path $PSScriptRoot "..\..")).Path
if ([string]::IsNullOrWhiteSpace($CorpusPath)) {
    $CorpusPath = Join-Path $PSScriptRoot "e2e-typing-corpus.json"
}
if ([string]::IsNullOrWhiteSpace($OutPath)) {
    $OutPath = Join-Path $repoRoot "artifacts\results\windows-ui-typing-e2e.json"
}
if (-not (Test-Path $CorpusPath)) {
    throw "Corpus file not found: $CorpusPath"
}

$corpus = Get-Content -Path $CorpusPath -Raw -Encoding UTF8 | ConvertFrom-Json
$cases = @($corpus.cases)
if (-not [string]::IsNullOrWhiteSpace($CaseFilter)) {
    $cases = @($cases | Where-Object { $_.name -like "*$CaseFilter*" })
}
if ($cases.Count -eq 0) {
    throw "No matching cases in $CorpusPath (filter='$CaseFilter')"
}

Add-Type -AssemblyName UIAutomationClient
Add-Type -TypeDefinition @"
using System;
using System.Runtime.InteropServices;

public static class E2eWinImeKeys {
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
    [DllImport("user32.dll")] public static extern IntPtr GetForegroundWindow();
    [DllImport("user32.dll")] public static extern bool BringWindowToTop(IntPtr h);
    [DllImport("user32.dll")] public static extern uint GetWindowThreadProcessId(IntPtr h, out uint pid);
    [DllImport("kernel32.dll")] public static extern uint GetCurrentThreadId();
    [DllImport("user32.dll")] public static extern bool AttachThreadInput(uint a, uint b, bool attach);

    const uint KEYEVENTF_KEYUP = 0x0002;
    const uint KEYEVENTF_EXTENDEDKEY = 0x0001;

    public static bool Activate(IntPtr hwnd) {
        uint fpid;
        IntPtr fg = GetForegroundWindow();
        uint curT = GetCurrentThreadId();
        uint fgT = GetWindowThreadProcessId(fg, out fpid);
        ShowWindow(hwnd, 9);
        bool att = fgT != 0 && fgT != curT && AttachThreadInput(curT, fgT, true);
        try {
            BringWindowToTop(hwnd);
            SetForegroundWindow(hwnd);
        } finally {
            if (att) AttachThreadInput(curT, fgT, false);
        }
        return GetForegroundWindow() == hwnd;
    }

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
        System.Threading.Thread.Sleep(12);
        Key(vk, downMs, afterMs, false);
        SendOne(0x10, true, false);
        System.Threading.Thread.Sleep(12);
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
    [E2eWinImeKeys]::Key(0x0D, 15, 50, $false)
    [E2eWinImeKeys]::Key(0x1B, 15, 50, $false)
    [E2eWinImeKeys]::CtrlKey(0x41)
    Start-Sleep -Milliseconds 70
    [E2eWinImeKeys]::Key(0x08, 18, 70, $false)
    Start-Sleep -Milliseconds 100
}

function Type-CharKey([char]$ch, [int]$afterMs) {
    $downMs = [math]::Max(8, [math]::Min(18, [int]($afterMs / 2)))
    switch ($ch) {
        ',' { [E2eWinImeKeys]::Key(0xBC, $downMs, $afterMs, $false); return }
        '.' { [E2eWinImeKeys]::Key(0xBE, $downMs, $afterMs, $false); return }
        '-' { [E2eWinImeKeys]::Key(0xBD, $downMs, $afterMs, $false); return }
        ' ' { [E2eWinImeKeys]::Key(0x20, $downMs, $afterMs, $false); return }
    }
    if ($ch -ge 'a' -and $ch -le 'z') {
        $vk = [uint16][char]::ToUpperInvariant($ch)
        [E2eWinImeKeys]::Key($vk, $downMs, $afterMs, $false)
    } elseif ($ch -ge 'A' -and $ch -le 'Z') {
        $vk = [uint16]$ch
        [E2eWinImeKeys]::Shifted($vk, $downMs, $afterMs)
    } elseif ($ch -ge '0' -and $ch -le '9') {
        $vk = [uint16]$ch
        [E2eWinImeKeys]::Key($vk, $downMs, $afterMs, $false)
    } else {
        throw "Unsupported character in Windows E2E key emulation: '$ch'"
    }
}

function Wait-StableText($hwnd, [int]$timeoutMs = 2000) {
    $sw = [System.Diagnostics.Stopwatch]::StartNew()
    $last = ""
    $stableTicks = 0
    while ($sw.ElapsedMilliseconds -lt $timeoutMs) {
        $cur = Read-NotepadText $hwnd
        if ($cur.Length -gt 0 -and $cur -eq $last) {
            $stableTicks++
            if ($stableTicks -ge 4) {
                return @{ Text = $cur; ElapsedMs = $sw.Elapsed.TotalMilliseconds }
            }
        } else {
            $last = $cur
            $stableTicks = 0
        }
        Start-Sleep -Milliseconds 30
    }
    return @{ Text = $last; ElapsedMs = $sw.Elapsed.TotalMilliseconds }
}

function Get-ProfilesToRun([string]$profileName) {
    if ($profileName -eq "all") {
        return @("burst", "human", "mid_flight_cancel")
    }
    return @($profileName)
}

function Next-KeyDelayMs([string]$profileName, [int]$baseDelayMs, [int]$charIndex, [System.Random]$rng) {
    switch ($profileName) {
        "burst" {
            return $rng.Next(8, 17)
        }
        "human" {
            # Realistic typing cadence (40-100ms) plus periodic clause pauses (140-270ms)
            # so live conversion and typo correction occasionally start mid-typing.
            if ($charIndex -gt 0 -and ($charIndex % $rng.Next(7, 13)) -eq 0) {
                return $rng.Next(140, 271)
            }
            return $rng.Next(40, 101)
        }
        "mid_flight_cancel" {
            # Deliberately hit 150-240ms debounce/inference boundary on every keystroke
            # to stress in-flight conversion cancellation and typo-correction preemption.
            return $rng.Next(150, 241)
        }
        default {
            return $baseDelayMs
        }
    }
}

$settingsPath = Join-Path $env:APPDATA "Azookey\settings.json"
$settingsBackupBytes = $null
$settingsExisted = Test-Path $settingsPath
$learningOverridden = $false
if ($DisableLearning) {
    if ($settingsExisted) {
        $settingsBackupBytes = [System.IO.File]::ReadAllBytes($settingsPath)
        $settingsObj = [System.Text.Encoding]::UTF8.GetString($settingsBackupBytes) | ConvertFrom-Json
    } else {
        $settingsObj = [pscustomobject]@{}
        $settingsDir = Split-Path -Parent $settingsPath
        if ($settingsDir) { New-Item -ItemType Directory -Force -Path $settingsDir | Out-Null }
    }
    if (-not $settingsObj.PSObject.Properties["learning"] -or $null -eq $settingsObj.learning) {
        $settingsObj | Add-Member -NotePropertyName "learning" -NotePropertyValue ([pscustomobject]@{ mode = "disabled" }) -Force
    } else {
        $settingsObj.learning | Add-Member -NotePropertyName "mode" -NotePropertyValue "disabled" -Force
    }
    $utf8NoBom = New-Object System.Text.UTF8Encoding($false)
    [System.IO.File]::WriteAllText($settingsPath, ($settingsObj | ConvertTo-Json -Depth 12), $utf8NoBom)
    $learningOverridden = $true
    Get-Process azookey-server -ErrorAction SilentlyContinue | Stop-Process -Force -ErrorAction SilentlyContinue
    Start-Sleep -Milliseconds 500
    Write-Output "DisableLearning enabled: temporarily set learning.mode=disabled and restarted azookey-server"
}

$serverBefore = Get-Process azookey-server -ErrorAction SilentlyContinue | Select-Object -First 1
$serverPidBefore = if ($serverBefore) { $serverBefore.Id } else { 0 }

Get-Process notepad -ErrorAction SilentlyContinue | Stop-Process -Force -ErrorAction SilentlyContinue
Start-Sleep -Milliseconds 300
Start-Process notepad.exe
Start-Sleep -Milliseconds 1400
$note = Get-Process notepad | Where-Object { $_.MainWindowHandle -ne 0 } | Select-Object -First 1
if (-not $note) { throw "Notepad did not open" }
$hwnd = $note.MainWindowHandle
[void][E2eWinImeKeys]::Activate($hwnd)
[void][E2eWinImeKeys]::SetForegroundWindow($hwnd)
Start-Sleep -Milliseconds 500

$results = New-Object System.Collections.Generic.List[object]
$failures = 0

try {
    # Ensure ZeroConvert IME is in Kana mode
    Clear-Notepad $hwnd
    Type-CharKey 'a' 35
    Start-Sleep -Milliseconds 150
    [E2eWinImeKeys]::Key(0x0D, 20, 100, $false)
    $probe = (Wait-StableText $hwnd 900).Text
    if ($probe -ne ([string][char]0x3042)) {
        Clear-Notepad $hwnd
        [E2eWinImeKeys]::Key(0xF3, 20, 250, $false)
        Type-CharKey 'a' 35
        Start-Sleep -Milliseconds 150
        [E2eWinImeKeys]::Key(0x0D, 20, 100, $false)
        $probe = (Wait-StableText $hwnd 900).Text
        if ($probe -ne ([string][char]0x3042)) {
            Clear-Notepad $hwnd
            [E2eWinImeKeys]::CtrlKey(0x20)
            Start-Sleep -Milliseconds 250
            Type-CharKey 'a' 35
            Start-Sleep -Milliseconds 150
            [E2eWinImeKeys]::Key(0x0D, 20, 100, $false)
            $probe = (Wait-StableText $hwnd 900).Text
        }
    }
    if ($probe -ne ([string][char]0x3042)) {
        throw "ZeroConvert IME did not enter Kana mode (probe='$probe')"
    }

    # Warmup
    Clear-Notepad $hwnd
    foreach ($ch in "nihongotesuto".ToCharArray()) { Type-CharKey $ch 25 }
    Start-Sleep -Milliseconds 350
    [E2eWinImeKeys]::Key(0x0D, 18, 80, $false)
    $null = Wait-StableText $hwnd 1200
    if ($serverPidBefore -eq 0) {
        $serverAfterWarmup = Get-Process azookey-server -ErrorAction SilentlyContinue | Select-Object -First 1
        if ($serverAfterWarmup) { $serverPidBefore = $serverAfterWarmup.Id }
    }

    $profilesToRun = Get-ProfilesToRun $SpeedProfile
    $rng = New-Object System.Random($Seed)
    Write-Output ("Running Windows E2E UI typing: profiles=({0}) seed={1} cases={2} repeat={3} disable_learning={4}" -f ($profilesToRun -join ","), $Seed, $cases.Count, $Repeat, [bool]$DisableLearning)

    for ($round = 1; $round -le $Repeat; $round++) {
        foreach ($activeProfile in $profilesToRun) {
            foreach ($c in $cases) {
                Clear-Notepad $hwnd
                $baseDelay = if ($c.PSObject.Properties['key_delay_ms'] -and $c.key_delay_ms) { [int]$c.key_delay_ms } else { $KeyDelayMs }
                $sw = [System.Diagnostics.Stopwatch]::StartNew()
                $keyCount = 0
                $typedIndex = 0

                foreach ($step in $c.steps) {
                    switch ($step.op) {
                        "type" {
                            foreach ($ch in ([string]$step.text).ToCharArray()) {
                                $delay = Next-KeyDelayMs $activeProfile $baseDelay $typedIndex $rng
                                Type-CharKey $ch $delay
                                $keyCount++
                                $typedIndex++
                            }
                        }
                        "backspace" {
                            $cnt = if ($step.count) { [int]$step.count } else { 1 }
                            for ($i = 0; $i -lt $cnt; $i++) {
                                $bsDelay = if ($activeProfile -eq "mid_flight_cancel") { $rng.Next(140, 210) } else { 45 }
                                [E2eWinImeKeys]::Key(0x08, 16, $bsDelay, $false)
                                $keyCount++
                            }
                        }
                        "left" {
                            $cnt = if ($step.count) { [int]$step.count } else { 1 }
                            for ($i = 0; $i -lt $cnt; $i++) {
                                [E2eWinImeKeys]::Key(0x25, 16, 55, $true)
                                $keyCount++
                            }
                        }
                        "right" {
                            $cnt = if ($step.count) { [int]$step.count } else { 1 }
                            for ($i = 0; $i -lt $cnt; $i++) {
                                [E2eWinImeKeys]::Key(0x27, 16, 55, $true)
                                $keyCount++
                            }
                        }
                        "wait" {
                            Start-Sleep -Milliseconds ([int]$step.ms)
                        }
                        "commit" {
                            [E2eWinImeKeys]::Key(0x0D, 18, 80, $false)
                            $keyCount++
                        }
                        default {
                            throw "Unknown step op: $($step.op)"
                        }
                    }
                }

                $wait = Wait-StableText $hwnd 2200
                $output = $wait.Text
                $elapsedMs = [math]::Round($sw.Elapsed.TotalMilliseconds, 1)

                $caseErrors = New-Object System.Collections.Generic.List[string]
                if ([string]::IsNullOrWhiteSpace($output)) {
                    $caseErrors.Add("output is empty")
                }
                $minLen = if ($c.PSObject.Properties['min_length'] -and $c.min_length) { [int]$c.min_length } else { 1 }
                if ($output.Length -lt $minLen) {
                    $caseErrors.Add("output length $($output.Length) < min_length $minLen (possible text loss)")
                }
                if ($c.PSObject.Properties['must_contain_any'] -and $c.must_contain_any) {
                    $matched = $false
                    foreach ($token in $c.must_contain_any) {
                        if ($output.Contains([string]$token)) { $matched = $true; break }
                    }
                    if (-not $matched) {
                        $caseErrors.Add("output did not contain any expected token: $(($c.must_contain_any -join ', '))")
                    }
                }

                $serverNow = Get-Process azookey-server -ErrorAction SilentlyContinue | Select-Object -First 1
                $serverPidNow = if ($serverNow) { $serverNow.Id } else { 0 }
                if ($serverPidBefore -ne 0 -and $serverPidNow -ne $serverPidBefore) {
                    $caseErrors.Add("azookey-server crashed or restarted (pid $serverPidBefore -> $serverPidNow)")
                    $serverPidBefore = $serverPidNow
                }

                $passed = ($caseErrors.Count -eq 0)
                if (-not $passed) { $failures++ }
                $statusLabel = if ($passed) { "PASS" } else { "FAIL" }
                $preview = if ($output.Length -gt 50) { $output.Substring(0, 50) + "..." } else { $output }
                Write-Output ("[{0}] r{1} [{2,-17}] {3,-32} | keys={4,3} len={5,3} {6,6:F0}ms | {7}" -f $statusLabel, $round, $activeProfile, $c.name, $keyCount, $output.Length, $elapsedMs, $preview)
                foreach ($err in $caseErrors) {
                    Write-Output ("       ERR: $err")
                }

                $results.Add([pscustomobject]@{
                    round = $round
                    speed_profile = $activeProfile
                    name = $c.name
                    passed = $passed
                    keys = $keyCount
                    length = $output.Length
                    elapsed_ms = $elapsedMs
                    output = $output
                    errors = @($caseErrors)
                })
            }
        }
    }
} finally {
    try { Clear-Notepad $hwnd } catch {}
    $note | Stop-Process -Force -ErrorAction SilentlyContinue
    if ($learningOverridden) {
        try {
            if ($settingsExisted -and $null -ne $settingsBackupBytes) {
                [System.IO.File]::WriteAllBytes($settingsPath, $settingsBackupBytes)
            } elseif (-not $settingsExisted -and (Test-Path $settingsPath)) {
                Remove-Item -Force $settingsPath -ErrorAction SilentlyContinue
            }
            Get-Process azookey-server -ErrorAction SilentlyContinue | Stop-Process -Force -ErrorAction SilentlyContinue
            Write-Output "Restored original settings.json and stopped temporary azookey-server"
        } catch {
            Write-Warning "Failed to restore settings.json: $_"
        }
    }
}

$dir = Split-Path -Parent $OutPath
if ($dir) { New-Item -ItemType Directory -Force -Path $dir | Out-Null }
$payload = [pscustomobject]@{
    platform = "windows"
    corpus = $CorpusPath
    timestamp = (Get-Date).ToString("o")
    speed_profile = $SpeedProfile
    seed = $Seed
    repeat = $Repeat
    disable_learning = [bool]$DisableLearning
    total_cases = $results.Count
    failures = $failures
    results = $results
}
$payload | ConvertTo-Json -Depth 6 | Set-Content -Path $OutPath -Encoding UTF8
Write-Output ("SUMMARY: total={0} failures={1} saved={2}" -f $results.Count, $failures, $OutPath)

if ($failures -gt 0) {
    exit 1
}
