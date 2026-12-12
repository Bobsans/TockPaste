[CmdletBinding()]
param()

$ErrorActionPreference = 'Stop'

$projectRoot = Split-Path -Parent $PSScriptRoot
$target = 'x86_64-pc-windows-msvc'

Push-Location -LiteralPath $projectRoot
try {
    cargo build --locked --release --package tockpaste-app --bin tockpaste --target $target
    if ($LASTEXITCODE -ne 0) {
        exit $LASTEXITCODE
    }

    $metadataJson = cargo metadata --locked --no-deps --format-version 1
    if ($LASTEXITCODE -ne 0) {
        exit $LASTEXITCODE
    }

    $targetDirectory = ($metadataJson | ConvertFrom-Json).target_directory
    $executable = Join-Path $targetDirectory "$target\release\tockpaste.exe"
    $distDirectory = Join-Path $projectRoot 'dist'
    $outputPath = Join-Path $distDirectory 'tockpaste.exe'

    New-Item -Path $distDirectory -ItemType Directory -Force | Out-Null
    Copy-Item -LiteralPath $executable -Destination $outputPath -Force
    Write-Output $outputPath
} finally {
    Pop-Location
}
