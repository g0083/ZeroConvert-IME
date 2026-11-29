# Run in a dedicated PowerShell process. No COM registration or GUI input.
param(
    [ValidateSet('x64','x86')]
    [string]$Architecture = 'x64',
    [string]$ClientDll,
    [switch]$InitialMode
)
$ErrorActionPreference = 'Stop'
$PSNativeCommandUseErrorActionPreference = $false
$project = (Resolve-Path (Join-Path $PSScriptRoot '../../../..')).Path
$scratch = Join-Path $project '_tmp'
New-Item -ItemType Directory -Path $scratch -Force | Out-Null
$env:TEMP = $scratch
$env:TMP = $scratch

$community = Join-Path $env:ProgramFiles 'Microsoft Visual Studio/2022/Community'
Import-Module (Join-Path $community 'Common7/Tools/Microsoft.VisualStudio.DevShell.dll')
Enter-VsDevShell -VsInstallPath $community -SkipAutomaticLocation -DevCmdArguments "-arch=$Architecture -host_arch=x64"
$bin = Join-Path $env:VCToolsInstallDir "bin/Hostx64/$Architecture"
foreach ($name in 'cl.exe','link.exe') {
    $tool = (Get-Command $name -CommandType Application | Select-Object -First 1).Source
    if (!$tool.StartsWith("$community\", [StringComparison]::OrdinalIgnoreCase) -or
        $tool -ne (Join-Path $bin $name)) { throw "Unexpected tool: $tool" }
}
$tag = if ($Architecture -eq 'x86') { 'imm32-x86' } else { 'imm32' }
if ($InitialMode) {
    $tag = "imm32-initial-$Architecture"
    $usePublishedDll = !$ClientDll
    if ($usePublishedDll) {
        $filename = if ($Architecture -eq 'x86') { 'azookey32.dll' } else { 'azookey_windows.dll' }
        $ClientDll = Join-Path $project "artifacts/initial_mode_20261130/$filename"
    }
}
$exe = Join-Path $scratch "$($tag)_harness.exe"
$obj = Join-Path $scratch "$($tag)_harness.obj"
& cl.exe /nologo /EHsc /std:c++17 /W4 /DUNICODE /D_UNICODE (Join-Path $PSScriptRoot 'imm32_harness.cpp') "/Fo$obj" "/Fe$exe" /link ole32.lib oleaut32.lib uuid.lib user32.lib imm32.lib
if ($LASTEXITCODE -ne 0) { throw "C++ build failed ($LASTEXITCODE)" }

$hashes = [ordered]@{
    sweet = '77C6D196C68709C0AE8BEA5A05826EA453CC2E9BC67546D6D0EBF1EC98BCAD41'
    fidelity = '35F059306204839A4C898754BD9C0CFFB461456D9B04B1280A0447FE32244097'
}
$inputs = @{}
$manifestArch = 'amd64'
$machine = 0x8664
if ($Architecture -eq 'x86') {
    $machine = 0x014C
    $manifestArch = 'x86'
    $registry = [Microsoft.Win32.RegistryKey]::OpenBaseKey('ClassesRoot','Registry32')
    $key = $registry.OpenSubKey('CLSID\{FFDEFE79-2FC2-11EF-B16B-94E70B2C378C}\InprocServer32')
    if (!$key) { throw '32-bit TIP is not registered' }
    try { $inputs.official = $key.GetValue('') } finally { $key.Dispose(); $registry.Dispose() }
    if ([IO.Path]::GetFileName($inputs.official) -ne 'azookey32.dll') { throw "Unexpected registered DLL: $($inputs.official)" }
    $inputs.current = if ($ClientDll) { (Resolve-Path -LiteralPath $ClientDll).Path } else { Join-Path $project 'artifacts/build32_20261130/azookey32.dll' }
    $hashes = [ordered]@{
        official = 'D6008C386A34880D752998DB3400E28D75E6BFA6C4E35B75A02EF7DE3F0C52D8'
        current = if ($ClientDll) { (Get-FileHash -LiteralPath $inputs.current).Hash } else { 'CDA5CC7AC61BBBF5ED70FAA66CF510C00476D8FA6C63E6927B150EE74BEABE0D' }
    }
} else {
    foreach ($version in $hashes.Keys) {
        $inputs[$version] = Join-Path $project "artifacts/openclose_$($version)_20261130/azookey_windows.dll"
    }
    if ($ClientDll) {
        $inputs.current = (Resolve-Path -LiteralPath $ClientDll).Path
        $hashes.current = (Get-FileHash -LiteralPath $inputs.current).Hash
    }
}
if ($InitialMode -and $usePublishedDll) {
    $hashes.current = if ($Architecture -eq 'x86') {
        'CA6DE95056BA792BEE4046A70FAF41C0E0E02B0545A6B124463D17FC75C7FA2A'
    } else {
        'DEA22159C7A5043C88ED83BF16949A52F53DC7A3E50B6812E47D6E9BD9275B28'
    }
}
function Assert-Machine([string]$Path) {
    $reader = [IO.BinaryReader]::new([IO.File]::OpenRead($Path))
    try {
        $reader.BaseStream.Position = 60
        $reader.BaseStream.Position = $reader.ReadInt32()
        if ($reader.ReadUInt32() -ne 0x4550 -or $reader.ReadUInt16() -ne $machine) { throw "Unexpected PE machine: $Path" }
    } finally { $reader.Dispose() }
}
Assert-Machine $exe
$unexpected = @()
foreach ($version in $hashes.Keys) {
    $dll = $inputs[$version]
    Assert-Machine $dll
    Write-Output "$version $dll SHA256=$($hashes[$version])"
    if ((Get-FileHash -LiteralPath $dll).Hash -ne $hashes[$version]) { throw "Unexpected input: $dll" }
    $dir = Join-Path $scratch "$tag-$version"
    New-Item -ItemType Directory -Path $dir -Force | Out-Null
    $copy = Join-Path $dir 'azookey_windows.dll'
    Copy-Item -LiteralPath $dll -Destination $copy -Force
    if ((Get-FileHash -LiteralPath $copy).Hash -ne $hashes[$version]) { throw "Copy mismatch: $copy" }
    $manifest = Join-Path $dir 'host.manifest'
    @"
<?xml version="1.0" encoding="UTF-8" standalone="yes"?>
<assembly xmlns="urn:schemas-microsoft-com:asm.v1" manifestVersion="1.0">
  <assemblyIdentity type="win32" name="Imm32Harness.$version" version="1.0.0.0" processorArchitecture="$manifestArch"/>
  <file name="azookey_windows.dll">
    <comClass clsid="{FFDEFE79-2FC2-11EF-B16B-94E70B2C378C}" threadingModel="Apartment"/>
  </file>
</assembly>
"@ | Set-Content -LiteralPath $manifest -Encoding ascii
    $modes = 'absent','present'
    if ($InitialMode -and $version -eq 'current') {
        $modes += 'unset','himc-closed','himc-open','stale','document-open'
    }
    foreach ($mode in $modes) {
        $log = Join-Path $scratch "$tag-$version-$mode.log"
        & $exe $manifest $copy $mode > $log
        $code = $LASTEXITCODE
        Get-Content -LiteralPath $log
        $failed = @(Select-String -LiteralPath $log -Pattern '^FAIL ' | ForEach-Object { $_.Line })
        Write-Output "$version $mode exit=$code"
        if ($version -eq 'official' -and $code -eq 8 -and $failed.Count -gt 0 -and
            (Select-String -LiteralPath $log -Pattern '^(PASS|FAIL) thread manager deactivated$' -Quiet)) { continue }
        if ($version -eq 'sweet' -and $mode -eq 'absent') {
            $expected = 'FAIL ordinary OFF','FAIL preserved ON','FAIL ordinary ON','FAIL preserved OFF'
            if ($code -eq 8 -and ($failed -join '|') -eq ($expected -join '|')) { continue }
        } elseif ($code -eq 0 -and $failed.Count -eq 0) { continue }
        $unexpected += "$version/$mode"
    }
}
if ($unexpected.Count) { throw "Unexpected results: $($unexpected -join ', ')" }
