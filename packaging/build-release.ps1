# Builds everything for a release of VlyGet, into the folder dist. It asks for the passphrase of your key, and
# uploads nothing.
#
#   .\packaging\build-release.ps1 -Key "$HOME\Keys\package-2027.vlykey"
param(
    [Parameter(Mandatory)] [string] $Key,
    # Where the files of this release will be.
    [string] $BaseUrl
)
$ErrorActionPreference = 'Stop'

function Invoke-Checked([string] $Program, [string[]] $Arguments) {
    & $Program @Arguments
    if ($LASTEXITCODE -ne 0) { throw "$Program failed with exit code $LASTEXITCODE." }
}

$root = Split-Path $PSScriptRoot
$dist = Join-Path $root 'dist'
Push-Location $root
try {
    $metadata = cargo metadata --no-deps --format-version 1 | ConvertFrom-Json
    $version = ($metadata.packages | Where-Object name -eq 'vlyget-cli').version
    if (-not $BaseUrl) { $BaseUrl = "https://github.com/vlyth-exe/vlyget/releases/download/v$version" }
    if (Test-Path -LiteralPath $dist) { throw "$dist already exists. Look at what's in it, and move it away." }
    New-Item -ItemType Directory -Path $dist | Out-Null

    Invoke-Checked cargo @('build', '--release', '--workspace')
    $built = Join-Path $metadata.target_directory 'release'
    $package = Join-Path $dist "vlyget-$version.vly"
    $manifest = Join-Path $PSScriptRoot 'vlyget.json'
    $publish = Join-Path $built 'vlyget-publish.exe'
    Invoke-Checked $publish @('pack', $built, '--manifest', $manifest, '--version', $version, '--key', $Key, '--out', $package)
    # Nobody could install one that VlyGet doesn't trust.
    Invoke-Checked $publish @('verify', $package)

    # What the installer downloads: a VlyGet to start with, and its package.
    $parts = Join-Path $dist 'parts'
    New-Item -ItemType Directory -Path $parts | Out-Null
    Copy-Item -LiteralPath (Join-Path $built 'vlyget.exe') -Destination $parts
    Copy-Item -LiteralPath $package -Destination (Join-Path $parts 'vlyget.vly')
    $zip = Join-Path $dist "vlyget-$version.zip"
    Compress-Archive -Path (Join-Path $parts '*') -DestinationPath $zip
    Remove-Item -LiteralPath $parts -Recurse

    $script = [IO.File]::ReadAllText((Join-Path $PSScriptRoot 'install.ps1'))
    $script = $script.Replace('{{URL}}', "$BaseUrl/vlyget-$version.zip").Replace('{{VERSION}}', $version)
    $script = $script.Replace('{{SHA256}}', (Get-FileHash -LiteralPath $zip -Algorithm SHA256).Hash.ToLower())
    [IO.File]::WriteAllText((Join-Path $dist 'install.ps1'), $script)

    Write-Host "`nUpload these to the release v$version, so that they're at $BaseUrl"
    Get-ChildItem -LiteralPath $dist | ForEach-Object { Write-Host "  $($_.Name)" }
    Write-Host "Then: vlyget-publish add $BaseUrl/vlyget-$version.vly"
} finally {
    Pop-Location
}
