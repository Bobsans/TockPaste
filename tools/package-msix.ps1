#requires -Version 7.3
[CmdletBinding()]
param([switch]$SkipPrerelease)

$ErrorActionPreference = 'Stop'
$PSNativeCommandUseErrorActionPreference = $true
$root = Split-Path -Parent $PSScriptRoot
$target = 'x86_64-pc-windows-msvc'
$template = Join-Path $root 'packaging/windows'

Push-Location -LiteralPath $root
try {
    $metadata = cargo metadata --locked --no-deps --format-version 1 | ConvertFrom-Json
    $version = ($metadata.packages | Where-Object name -eq 'tockpaste-app').version
    if ($SkipPrerelease -and $version -match '[-+]') {
        Write-Host "Skipping Store packaging for $version"
        return
    }
    if ($version -notmatch '^[1-9]\d*\.\d+\.\d+$' -or
        ($version.Split('.') | Where-Object { [int]$_ -gt 65535 })) {
        throw "Expected a stable version with a nonzero major and parts up to 65535, got $version"
    }
    $msixVersion = "$version.0"
    $sdkRoot = Join-Path ${env:ProgramFiles(x86)} 'Windows Kits/10/bin'
    $sdk = Get-ChildItem -LiteralPath $sdkRoot -Directory |
        Where-Object { $_.Name -match '^10\.0\.\d+\.\d+$' -and
            (Test-Path -LiteralPath "$_/x64/makeappx.exe") -and (Test-Path -LiteralPath "$_/x64/makepri.exe") } |
        Sort-Object { [version]$_.Name } -Descending | Select-Object -First 1
    if (!$sdk) { throw 'Install the Windows SDK with MakeAppx and MakePri' }

    $executable = cargo build-release --target $target
    $exe = Get-Item -LiteralPath $executable
    if ($exe.VersionInfo.ProductVersion -ne $version -or $exe.VersionInfo.FileVersionRaw -ne [version]$msixVersion) {
        throw "Windows executable version does not match $msixVersion"
    }

    $dist = New-Item -ItemType Directory -Force -Path 'dist'
    $package = Join-Path $dist.FullName "TockPaste_$($msixVersion)_x64.msix"
    $work = New-Item -ItemType Directory -Path (Join-Path $dist.FullName "msix-$([guid]::NewGuid())")
    try {
        $stage = New-Item -ItemType Directory -Path "$work/layout"
        $manifest = Join-Path $work.FullName 'AppxManifest.xml'
        $xml = Get-Content -LiteralPath "$template/AppxManifest.xml" -Raw
        [IO.File]::WriteAllText($manifest, $xml.Replace('@VERSION@', $msixVersion))

        $assets = New-Item -ItemType Directory -Path "$stage/Assets"
        Add-Type -AssemblyName System.Drawing
        $logos = @{ StoreLogo = 50; Square44x44Logo = 44; Square150x150Logo = 150 }
        foreach ($logo in $logos.Keys) {
            foreach ($scale in 100, 200, 400) {
                $file = "$template/Assets/$logo.scale-$scale.png"
                $size = $logos[$logo] * $scale / 100
                $image = [Drawing.Image]::FromFile($file)
                try {
                    if ($image.Width -ne $size -or $image.Height -ne $size -or
                        $image.RawFormat.Guid -ne [Drawing.Imaging.ImageFormat]::Png.Guid) {
                        throw "Expected a $size x $size PNG at $file"
                    }
                } finally {
                    $image.Dispose()
                }
                Copy-Item -LiteralPath $file -Destination $assets.FullName
            }
        }

        # Reuse the exact PNG frames from the portable icon for taskbar and
        # Alt+Tab. Windows adds a solid plate when only scale assets exist.
        $ico = [IO.File]::ReadAllBytes("$root/crates/tockpaste-app/assets/tockpaste.ico")
        $frames = [BitConverter]::ToUInt16($ico, 4)
        for ($i = 0; $i -lt $frames; $i++) {
            $entry = 6 + 16 * $i
            $size = if ($ico[$entry]) { $ico[$entry] } else { 256 }
            $length = [BitConverter]::ToUInt32($ico, $entry + 8)
            $offset = [BitConverter]::ToUInt32($ico, $entry + 12)
            if ([BitConverter]::ToUInt32($ico, $offset) -ne 0x474e5089) {
                throw "Expected a PNG frame for size $size in tockpaste.ico"
            }
            $png = [byte[]]::new($length)
            [Array]::Copy($ico, $offset, $png, 0, $length)
            foreach ($variant in '', '_altform-unplated', '_altform-lightunplated') {
                [IO.File]::WriteAllBytes("$assets/Square44x44Logo.targetsize-$size$variant.png", $png)
            }
        }

        & "$sdk/x64/makepri.exe" new /pr $stage.FullName /cf "$template/priconfig.xml" /mn $manifest /of "$stage/resources.pri"
        & "$sdk/x64/makepri.exe" dump /if "$stage/resources.pri" /of "$work/index.xml"
        [xml]$index = Get-Content -LiteralPath "$work/index.xml" -Raw
        foreach ($logo in $logos.Keys) {
            $resource = $index.SelectSingleNode("//NamedResource[@name='$logo.png']")
            $expected = if ($logo -eq 'Square44x44Logo') { 3 + 3 * $frames } else { 3 }
            if (!$resource -or !$resource.uri.EndsWith("/Files/Assets/$logo.png") -or $resource.Candidate.Count -ne $expected) {
                throw "Missing or incomplete Assets/$logo.png in resources.pri"
            }
        }

        Copy-Item -LiteralPath $manifest, $exe.FullName, 'LICENSE' -Destination $stage.FullName
        & "$sdk/x64/makeappx.exe" pack /d $stage.FullName /p $package /o
        Write-Host "Unsigned Microsoft Store package: $package"
    } finally {
        if ($work.Parent.FullName -eq $dist.FullName -and $work.Name -match '^msix-[a-f0-9-]{36}$') {
            Remove-Item -LiteralPath $work.FullName -Recurse -Force
        }
    }
} finally {
    Pop-Location
}
