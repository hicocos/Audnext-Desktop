param([switch]$Smoke)
$ErrorActionPreference = 'Stop'

Push-Location (Join-Path $PSScriptRoot '../..')
try {
    # setup-msbuild adds MSBuild to PATH without running vcvars. Locate the
    # selected VS installation's redistributables even in a plain shell.
    $locator = Join-Path ${env:ProgramFiles(x86)} 'Microsoft Visual Studio\Installer\vswhere.exe'
    $installation = & $locator -latest -products '*' -requires Microsoft.VisualStudio.Component.VC.Tools.x86.x64 -property installationPath
    if (!$installation) { throw 'Could not locate Visual Studio C++ desktop tools' }
    $redist = Join-Path $installation 'VC\Redist\MSVC'
    $candidates = Get-ChildItem -Path (Join-Path $redist '*\x64\Microsoft.VC*.CRT') -Directory |
        Where-Object { $_.Parent.Parent.Name -match '^14\.\d+\.\d+$' } |
        Sort-Object { [version]$_.Parent.Parent.Name } -Descending
    $crt = $candidates | Where-Object {
        Test-Path -LiteralPath (Join-Path $_.FullName 'msvcp140_atomic_wait.dll')
    } | Select-Object -First 1
    if (!$crt) { throw "No x64 release CRT found in $redist" }
    Write-Output "Staging C++ runtime from $($crt.FullName)"

    cargo build --locked --release -p audnext-desktop
    if ($LASTEXITCODE) { throw "Rust build failed ($LASTEXITCODE)" }
    $outDir = Join-Path (Get-Location) "build/windows/"
    msbuild apps/windows/Audnext.vcxproj /restore /m /p:Configuration=Release /p:Platform=x64 "/p:OutDir=$outDir" /verbosity:minimal
    if ($LASTEXITCODE) { throw "WinUI build failed ($LASTEXITCODE)" }

    $exe = (Resolve-Path 'build/windows/Audnext.exe').Path
    Copy-Item -Path (Join-Path $crt.FullName '*.dll') -Destination $outDir -Force
    foreach ($name in 'audnext_desktop.dll', 'msvcp140.dll', 'msvcp140_atomic_wait.dll', 'vcruntime140.dll', 'vcruntime140_1.dll') {
        if (!(Test-Path -LiteralPath (Join-Path $outDir $name) -PathType Leaf)) {
            throw "Missing desktop runtime file: $name"
        }
    }
    if ($Smoke) {
        $env:AUDNEXT_WINDOW_TRACE = [System.IO.Path]::GetTempFileName()
        try {
            $process = Start-Process -FilePath $exe -ArgumentList '--smoke' -PassThru
            if (!$process.WaitForExit(60000)) {
                $process.Kill()
                throw 'Shelf smoke test timed out'
            }
            if ($process.ExitCode) { throw "Shelf smoke test failed ($($process.ExitCode))" }
        }
        finally {
            Get-Content -LiteralPath $env:AUDNEXT_WINDOW_TRACE
            Remove-Item -LiteralPath $env:AUDNEXT_WINDOW_TRACE -Force
            Remove-Item Env:AUDNEXT_WINDOW_TRACE
        }
        Write-Output 'Audnext WinUI shelf smoke test passed'
    }
    Write-Output $exe
}
finally {
    Pop-Location
}
