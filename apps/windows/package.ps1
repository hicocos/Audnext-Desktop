# Run after build.ps1. The EXE and ZIP must contain exactly the same application.
param([string]$Compiler = '')
$ErrorActionPreference = 'Stop'
$build = [IO.Path]::GetFullPath((Join-Path $PSScriptRoot '../../build'))
$source = Join-Path $build 'windows'
$staging = Join-Path $build 'installer'
$portable = Join-Path $staging 'portable'
$output = Join-Path $build 'packages'
$metadata = (Get-Item (Join-Path $source 'Audnext.exe')).VersionInfo
$version = $metadata.ProductVersion
$full = $metadata.FileVersionRaw.ToString()
if ($version -notmatch '^\d+\.\d+(\.\d+)?$' -or !($full.StartsWith("$version."))) {
    throw "Invalid Audnext executable version ($version / $full)"
}
if (!$Compiler) {
    $Compiler = Join-Path ([Environment]::GetFolderPath('ProgramFilesX86')) 'Inno Setup 6\ISCC.exe'
    if (!(Test-Path -LiteralPath $Compiler)) { $Compiler = (Get-Command ISCC.exe).Source }
}

if (Test-Path -LiteralPath $portable) { Remove-Item -LiteralPath $portable -Recurse -Force }
New-Item -Type Directory -Path $portable, $output -Force | Out-Null
Get-ChildItem -LiteralPath $source -File -Recurse | Where-Object {
    $_.Extension -notin '.pdb', '.lib', '.exp'
} | ForEach-Object {
    $target = Join-Path $portable ([IO.Path]::GetRelativePath($source, $_.FullName))
    [IO.Directory]::CreateDirectory([IO.Path]::GetDirectoryName($target)) | Out-Null
    Copy-Item -LiteralPath $_.FullName -Destination $target
}
foreach ($name in 'Audnext.exe','audnext_desktop.dll','msvcp140.dll','Audnext.ico','Controls\download.png') {
    if (!(Test-Path -LiteralPath (Join-Path $portable $name) -PathType Leaf)) { throw "Missing $name" }
}

# 6.7 ships this translation separately. Pin the exact Inno Setup source and verify it.
$language = Join-Path $staging 'ChineseSimplified.isl'
$hash = '7d544b9bb1d142cfa11f2e5d3cc8abe2e55f8e066c5124e3772675aa236e1278'
if (!(Test-Path -LiteralPath $language) -or (Get-FileHash $language).Hash -ne $hash) {
    Invoke-WebRequest -Uri 'https://raw.githubusercontent.com/jrsoftware/issrc/cfdf48923178df4b4f040e038b423aa555a61ffc/Files/Languages/Unofficial/ChineseSimplified.isl' -OutFile $language -MaximumRetryCount 3 -RetryIntervalSec 3
}
if ((Get-FileHash $language).Hash -ne $hash) { throw 'Inno Setup language file failed verification' }
$base = Join-Path $output "Audnext-Desktop-$version-Windows-x64"
if (Test-Path "$base.zip") { Remove-Item -LiteralPath "$base.zip" }
[IO.Compression.ZipFile]::CreateFromDirectory($portable, "$base.zip")
& $Compiler /Qp "/DAppVersion=$version" "/DFileVersion=$full" "/DBuildDir=$build" (Join-Path $PSScriptRoot 'Audnext.iss')
if ($LASTEXITCODE) { throw "Inno Setup failed ($LASTEXITCODE)" }
Get-FileHash "$base-Setup.exe", "$base.zip" | Format-List
