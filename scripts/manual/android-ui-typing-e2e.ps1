param(
    [string]$DeviceSerial = "",
    [string]$CorpusPath = "",
    [string]$CaseFilter = "",
    [int]$KeyDelayMs = 20,
    [ValidateSet("fixed", "burst", "human", "mid_flight_cancel", "all")]
    [string]$SpeedProfile = "human",
    [int]$Seed = 20261206,
    [int]$Repeat = 1,
    [switch]$SkipBuild,
    [switch]$SkipVerifySharedEngine,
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
    $OutPath = Join-Path $repoRoot "artifacts\results\android-ui-typing-e2e.json"
}
if (-not (Test-Path $CorpusPath)) {
    throw "Corpus file not found: $CorpusPath"
}

$adbArgs = @()
if (-not [string]::IsNullOrWhiteSpace($DeviceSerial)) {
    $adbArgs += @("-s", $DeviceSerial)
} else {
    $lines = @(& adb devices | Where-Object { $_ -match "\tdevice$" })
    if ($lines.Count -eq 0) {
        throw "No connected Android device found via adb devices. Connect a device and unlock the screen."
    }
    $firstSerial = ([string]$lines[0] -split "\t")[0].Trim()
    $adbArgs += @("-s", $firstSerial)
    Write-Output "Target Android device: $firstSerial"
}

if (-not $SkipBuild) {
    Push-Location (Join-Path $repoRoot "android")
    try {
        $gradleArgs = @(":rebuilt:installDebugAndroidTest")
        if ($SkipVerifySharedEngine) { $gradleArgs += @("-x", "verifySharedEngine") }
        & .\gradlew.bat @gradleArgs
        if ($LASTEXITCODE -ne 0) { throw "Gradle installDebugAndroidTest failed ($LASTEXITCODE)" }
    } finally {
        Pop-Location
    }
}

$remoteCorpus = "/data/local/tmp/e2e-typing-corpus.json"
& adb @adbArgs push $CorpusPath $remoteCorpus
if ($LASTEXITCODE -ne 0) { throw "adb push corpus failed" }

# Clear crash log buffer before run so we detect only crashes caused by this E2E session
& adb @adbArgs logcat -b crash -c 2>$null

$instArgs = @(
    "shell", "am", "instrument", "-w",
    "-e", "uiTypingE2eOnly", "true",
    "-e", "corpusPath", $remoteCorpus,
    "-e", "keyDelayMs", "$KeyDelayMs",
    "-e", "speedProfile", $SpeedProfile,
    "-e", "seed", "$Seed",
    "-e", "repeat", "$Repeat"
)
if (-not [string]::IsNullOrWhiteSpace($CaseFilter)) {
    $instArgs += @("-e", "caseFilter", $CaseFilter)
}
if ($DisableLearning) {
    $instArgs += @("-e", "disableLearning", "true")
}
$instArgs += "com.zeroconvert.ime.test/com.zeroconvert.ime.PortInstrumentationRunner"

$outputLines = & adb @adbArgs @instArgs
$instExit = $LASTEXITCODE
$outputLines | ForEach-Object { Write-Output $_ }

$crashLog = (& adb @adbArgs logcat -d -b crash -t 50 2>$null) -join "`n"
$hasCrash = $crashLog -match "com\.zeroconvert\.ime|FATAL EXCEPTION|SIGSEGV|SIGABRT"
if ($hasCrash) {
    Write-Output "CRASH_LOG_DETECTED:"
    Write-Output $crashLog
}

$dir = Split-Path -Parent $OutPath
if ($dir) { New-Item -ItemType Directory -Force -Path $dir | Out-Null }
$payload = [pscustomobject]@{
    platform = "android"
    corpus = $CorpusPath
    timestamp = (Get-Date).ToString("o")
    repeat = $Repeat
    key_delay_ms = $KeyDelayMs
    speed_profile = $SpeedProfile
    seed = $Seed
    case_filter = $CaseFilter
    disable_learning = [bool]$DisableLearning
    instrumentation_exit = $instExit
    crash_detected = $hasCrash
    output = ($outputLines -join "`n")
    crash_log = if ($hasCrash) { $crashLog } else { "" }
}
$payload | ConvertTo-Json -Depth 4 | Set-Content -Path $OutPath -Encoding UTF8
Write-Output "Saved: $OutPath"

$failedLine = $outputLines | Where-Object { $_ -match "failures=[1-9]" -or $_ -match "^\[FAIL\]" }
if ($instExit -ne 0 -or $hasCrash -or $failedLine) {
    exit 1
}
