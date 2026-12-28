# Exercise the two *packaged* builds on a clean, disposable Windows runner.
$ErrorActionPreference = 'Stop'
if ($env:RUNNER_ENVIRONMENT -ne 'github-hosted' -or !$env:RUNNER_TEMP) {
    throw 'Run on a clean GitHub-hosted Windows runner only'
}
$bin = Join-Path $env:LOCALAPPDATA 'Programs\Audnext'
$dataFolder = Join-Path $env:LOCALAPPDATA 'Audnext\Desktop'
$menu = Join-Path ([Environment]::GetFolderPath('Programs')) 'Audnext.lnk'
$desktop = Join-Path ([Environment]::GetFolderPath('DesktopDirectory')) 'Audnext.lnk'
$key = 'HKCU:\Software\Microsoft\Windows\CurrentVersion\Uninstall\Audnext.Desktop_is1'
foreach ($path in $bin, $menu, $desktop, $key) {
    if (Test-Path -LiteralPath $path) { throw "Already exists: $path" }
}
$setup = (Get-Item 'build/packages/*-Windows-x64-Setup.exe').FullName
$zip = (Get-Item 'build/packages/*-Windows-x64.zip').FullName
$folder = Join-Path $env:RUNNER_TEMP "Audnext 测试 $([guid]::NewGuid())"
$portable = Join-Path $folder '便携版'
$sentinel = Join-Path $dataFolder "$([guid]::NewGuid()).keep"
$quiet = '/VERYSILENT /NORESTART /SUPPRESSMSGBOXES /SP-'

function Invoke-AudnextFixture([string]$File, [string]$Arguments) {
    $process = Start-Process -FilePath $File -ArgumentList $Arguments -PassThru
    if (!$process.WaitForExit(90000)) { throw "Timed out: $File" }
    if ($process.ExitCode) { throw "$File exited with code $($process.ExitCode)" }
}

function Assert-AudnextInstallation {
    foreach ($path in $key, $menu, $desktop, $sentinel, "$bin\unins000.exe") {
        if (!(Test-Path -LiteralPath $path)) { throw "Missing $path" }
    }
    $entry = Get-ItemProperty -LiteralPath $key
    if ($entry.InstallLocation.TrimEnd('\') -ne $bin -or $entry.DisplayVersion -ne (Get-Item "$bin\Audnext.exe").VersionInfo.ProductVersion) {
        throw 'Unexpected install location or version'
    }
    if ((Get-Content -LiteralPath $sentinel) -ne 'preserve') { throw 'User data changed' }
    Invoke-AudnextFixture "$bin\Audnext.exe" '--smoke'
}

[IO.Compression.ZipFile]::ExtractToDirectory($zip, $portable)
Invoke-AudnextFixture "$portable\Audnext.exe" '--smoke'
[IO.Directory]::CreateDirectory($dataFolder) | Out-Null
Set-Content -LiteralPath $sentinel -Value 'preserve'
try {
    Invoke-AudnextFixture $setup "$quiet /TASKS=desktopicon"
    Assert-AudnextInstallation
    # Check real in-place replacement with a missing runtime and a stale asset.
    Remove-Item -LiteralPath "$bin\audnext_desktop.dll"
    Set-Content -LiteralPath "$bin\Controls\download.png" -Value 'outdated'
    Invoke-AudnextFixture $setup $quiet
    Assert-AudnextInstallation
    $files = Get-ChildItem -LiteralPath $portable -File -Recurse
    foreach ($file in $files) {
        $rel = [IO.Path]::GetRelativePath($portable, $file.FullName)
        if ($file.Extension -in '.pdb', '.exp', '.lib' -or
            (Get-FileHash -LiteralPath $file.FullName).Hash -ne (Get-FileHash -LiteralPath (Join-Path $bin $rel)).Hash) {
            throw "Unexpected or mismatched file: $rel"
        }
    }
    Write-Host "Verified $($files.Count) portable and installed files."
} finally {
    if (Test-Path -LiteralPath "$bin\unins000.exe") {
        Invoke-AudnextFixture "$bin\unins000.exe" $quiet
    }
}
foreach ($path in $menu, $desktop, $key, "$bin\Audnext.exe", "$bin\audnext_desktop.dll") {
    if (Test-Path -LiteralPath $path) { throw "Uninstall left $path" }
}
if ((Get-Content -LiteralPath $sentinel) -ne 'preserve') { throw 'Uninstall changed user data' }
Remove-Item -LiteralPath $sentinel
Remove-Item -LiteralPath $folder -Recurse -Force
Write-Host 'Install, shortcuts, upgrade, launch, uninstall and data preservation passed.'
