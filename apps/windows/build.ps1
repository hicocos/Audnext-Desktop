param([switch]$Smoke)
$ErrorActionPreference = 'Stop'

Push-Location (Join-Path $PSScriptRoot '../..')
try {
    cargo build --locked --release -p audnext-desktop
    if ($LASTEXITCODE) { throw "Rust build failed ($LASTEXITCODE)" }
    $outDir = Join-Path (Get-Location) "build/windows/"
    msbuild apps/windows/Audnext.vcxproj /restore /m /p:Configuration=Release /p:Platform=x64 "/p:OutDir=$outDir" /verbosity:minimal
    if ($LASTEXITCODE) { throw "WinUI build failed ($LASTEXITCODE)" }

    $exe = (Resolve-Path 'build/windows/Audnext.exe').Path
    foreach ($name in 'audnext_desktop.dll', 'msvcp140.dll', 'msvcp140_atomic_wait.dll', 'vcruntime140.dll', 'vcruntime140_1.dll') {
        if (!(Test-Path -LiteralPath (Join-Path $outDir $name) -PathType Leaf)) {
            throw "Missing desktop runtime file: $name"
        }
    }
    if ($Smoke) {
        $process = Start-Process -FilePath $exe -ArgumentList '--smoke' -PassThru
        if (!$process.WaitForExit(60000)) {
            $process.Kill()
            throw 'Shelf smoke test timed out'
        }
        if ($process.ExitCode) { throw "Shelf smoke test failed ($($process.ExitCode))" }
        Write-Output 'Audnext WinUI shelf smoke test passed'
    }
    Write-Output $exe
}
finally {
    Pop-Location
}
