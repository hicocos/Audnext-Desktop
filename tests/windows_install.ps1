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

# Closing the window now keeps the player in the tray by default. Exercise
# the same explicit Quit path used by the in-app installer and Ctrl+Q.
Add-Type -TypeDefinition @'
using System;
using System.Runtime.InteropServices;
public static class AudnextWindow {
    [DllImport("user32.dll", EntryPoint="PostMessageW", SetLastError=true)]
    private static extern bool PostMessage(IntPtr window, uint message, UIntPtr wParam, IntPtr lParam);
    public static bool Quit(IntPtr window) {
        return PostMessage(window, 0x0112, new UIntPtr(0xE320u), IntPtr.Zero);
    }
}
'@
function Exit-AudnextFixture([System.Diagnostics.Process]$Process) {
    if (!$Process.MainWindowHandle -or
        ![AudnextWindow]::Quit($Process.MainWindowHandle) -or
        !$Process.WaitForExit(30000) -or $Process.ExitCode) {
        throw 'The installed app did not quit cleanly'
    }
}

function Invoke-AudnextFixture([string]$File, [string]$Arguments) {
    $process = Start-Process -FilePath $File -ArgumentList $Arguments -PassThru
    if (!$process.WaitForExit(90000)) { throw "Timed out: $File" }
    if ($process.ExitCode) { throw "$File exited with code $($process.ExitCode)" }
}

function Assert-AudnextInstallation {
    foreach ($path in $key, $menu, $desktop, $sentinel, "$bin\unins000.exe", "$bin\Audnext.install") {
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
    Invoke-AudnextFixture "$bin\unins000.exe" $quiet
    if (Test-Path -LiteralPath "$bin\Audnext.exe") { throw 'Clean install did not uninstall' }

    # Validate real upgrades and DPAPI migration from previous installer releases.
    $versions = [ordered]@{
        '0.7' = 'd53080c21619b0e4480bd2a787429fe274f12fb7aec311f9634ce8c93b4e93cb'
        '0.8' = '4dc0d7ae8aca6ee284fb81c8c60ff1dbaf60f76eceed6176844d6bc29e8340e8'
        '0.9' = '15894f6978808e7764b12030b8b59916d1f8a5ef2952c94e9b859d67b743ac13'
        '0.9.1' = 'f6676039669c82ea7d969ddd4eaaba4bfd5469e4f760b959b3b73280b2cb39b2'
        '0.9.2' = '80e5caa02e0fde6f8a9b6f6cc85c64fa9a2e4a438311fb00d3e5e1821e18d147'
    }
    foreach ($version in $versions.Keys) {
        $previous = Join-Path $folder "v$version"
        $oldSetup = Join-Path $folder "v$version-setup.exe"
        $asset = "https://github.com/hicocos/Audnext-Desktop/releases/download/v$version/Audnext-Desktop-$version-Windows-x64-Setup.exe"
        Invoke-WebRequest $asset -OutFile $oldSetup -MaximumRetryCount 3 -RetryIntervalSec 3
        if ((Get-FileHash $oldSetup).Hash -ne $versions[$version]) {
            throw "Unexpected $version installer"
        }
        Invoke-AudnextFixture $oldSetup "$quiet /TASKS=desktopicon"
        Assert-AudnextInstallation
        if ((Get-Item "$bin\Audnext.exe").VersionInfo.ProductVersion -ne $version) {
            throw "Expected installation of $version"
        }
        Copy-Item -LiteralPath $bin -Destination $previous -Recurse
        Invoke-AudnextFixture $setup $quiet
        Assert-AudnextInstallation
        if ((Get-Item "$bin\Audnext.exe").VersionInfo.ProductVersion -ne (Get-Item "$portable\Audnext.exe").VersionInfo.ProductVersion) {
            throw 'Installed version did not advance'
        }
        python tests/session_smoke.py "$bin\Audnext.exe" --upgrade-from "$previous\Audnext.exe"
        if ($LASTEXITCODE) { throw "Installed $version session migration failed" }
        Write-Host "Upgraded a verified $version installation and restored its protected login."
        if ($version -ne '0.9.2') {
            Invoke-AudnextFixture "$bin\unins000.exe" $quiet
        }
    }
    python tests/update_smoke.py "$bin\Audnext.exe"
    if ($LASTEXITCODE) { throw 'Installed update preview failed' }

    # 0.6 was the last portable-only version. Reuse its DPAPI record in the
    # installed app, against the isolated loopback fixture, never a real login.
    $oldArchive = Join-Path $folder 'v0.6.zip'
    $old = Join-Path $folder 'v0.6'
    Invoke-WebRequest 'https://github.com/hicocos/Audnext-Desktop/releases/download/v0.6/Audnext-Desktop-0.6-Windows-x64.zip' -OutFile $oldArchive -MaximumRetryCount 3 -RetryIntervalSec 3
    if ((Get-FileHash $oldArchive).Hash -ne 'f6bada60bf0fa0a0b60e196d5deb0c1b6c6a3945d27e16e5f40200b76547fee5') {
        throw 'Unexpected 0.6 archive'
    }
    [IO.Compression.ZipFile]::ExtractToDirectory($oldArchive, $old)
    python tests/session_smoke.py "$bin\Audnext.exe" --upgrade-from "$old\Audnext.exe"
    if ($LASTEXITCODE) { throw 'Portable-to-installed session migration failed' }

    # Check real in-place replacement with a missing runtime and a stale asset.
    Remove-Item -LiteralPath "$bin\audnext_desktop.dll"
    Set-Content -LiteralPath "$bin\Controls\download.png" -Value 'outdated'
    $pref = Join-Path $dataFolder 'updates\state.json'
    if (Test-Path -LiteralPath $pref) { throw 'Expected a clean update profile' }
    [IO.Directory]::CreateDirectory([IO.Path]::GetDirectoryName($pref)) | Out-Null
    Set-Content -LiteralPath $pref -Value '{"disabled":true}'
    Invoke-AudnextFixture $setup $quiet
    Assert-AudnextInstallation

    # Simulate the installed app's explicit "Exit and install" handoff. Leave
    # the old window open briefly so Setup also exercises its wait condition.
    $current = Start-Process "$bin\Audnext.exe" -PassThru
    $deadline = (Get-Date).AddSeconds(30)
    while (!$current.HasExited -and !$current.MainWindowHandle -and (Get-Date) -lt $deadline) {
        Start-Sleep -Milliseconds 250
        $current.Refresh()
    }
    if ($current.HasExited -or !$current.MainWindowHandle) { throw 'Could not open the app before updating' }
    $installer = Start-Process -FilePath $setup -PassThru -ArgumentList "/SP- /SILENT /NORESTART /AUDNEXTUPDATE=1 /AUDNEXTWAIT=$($current.Id)"
    Start-Sleep -Seconds 2
    if ($current.HasExited -or $installer.HasExited) { throw 'Installer did not wait for the app to exit' }
    Exit-AudnextFixture $current
    if (!$installer.WaitForExit(90000) -or $installer.ExitCode) { throw 'In-app install failed' }
    $deadline = (Get-Date).AddSeconds(30)
    do {
        Start-Sleep -Milliseconds 250
        $running = Get-Process -Name Audnext -ErrorAction SilentlyContinue |
            Where-Object { $_.Path -eq "$bin\Audnext.exe" -and $_.MainWindowHandle -ne 0 } |
            Select-Object -First 1
    } until ($running -or (Get-Date) -ge $deadline)
    if (!$running) { throw 'Installer did not restart the installed app' }
    Exit-AudnextFixture $running
    if (!(Get-Content $pref -Raw | ConvertFrom-Json).disabled) { throw 'Automatic update preference lost' }
    Remove-Item -LiteralPath $pref
    Write-Host 'The updated app relaunched, retained its preferences and closed cleanly.'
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
foreach ($path in $menu, $desktop, $key, "$bin\Audnext.exe", "$bin\audnext_desktop.dll", "$bin\Audnext.install") {
    if (Test-Path -LiteralPath $path) { throw "Uninstall left $path" }
}
if ((Get-Content -LiteralPath $sentinel) -ne 'preserve') { throw 'Uninstall changed user data' }
Remove-Item -LiteralPath $sentinel
Remove-Item -LiteralPath $folder -Recurse -Force
Write-Host 'Install, shortcuts, upgrade, launch, uninstall and data preservation passed.'
