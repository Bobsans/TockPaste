param(
    [string]$Inkscape = 'C:\Program Files\Inkscape\bin\inkscape.com',
    [string]$Scheme,
    [switch]$StoreOnly
)

$ErrorActionPreference = 'Stop'
$root = Split-Path -Parent $PSScriptRoot
$assets = Join-Path $root 'crates/tockpaste-app/assets'
$work = Join-Path $root 'target/icon-render'
New-Item -ItemType Directory -Force -Path $work | Out-Null
$source = Get-Content -LiteralPath (Join-Path $assets 'tockpaste.svg') -Raw
if (!$Scheme -or $Scheme -eq 'tockpaste') {
    $store = Join-Path $root 'packaging/windows/Assets'
    New-Item -ItemType Directory -Force -Path $store | Out-Null
    Push-Location -LiteralPath $store
    try {
        $logos = @{ StoreLogo = 50; Square44x44Logo = 44; Square150x150Logo = 150 }
        $actions = foreach ($logo in $logos.Keys) {
            foreach ($scale in 100, 200, 400) {
                $size = $logos[$logo] * $scale / 100
                "export-filename:$logo.scale-$scale.png;export-width:$size;export-height:$size;export-do"
            }
        }
        & $Inkscape (Join-Path $assets 'tockpaste.svg') "--actions=$($actions -join ';')"
        if ($LASTEXITCODE -ne 0) { throw 'Inkscape failed for Microsoft Store icons' }
    } finally {
        Pop-Location
    }
}
if ($StoreOnly) { return }
$sizes = 16, 20, 24, 32, 40, 48, 64, 128, 256

# Substitute only gradient stops. Geometry and alpha come from the original SVG.
$schemes = [ordered]@{
    'tockpaste'        = '51332b 241b1d fff1bc ffac38 ffd187 ffb849 f86a1d ffa939 f6751a ffc249 ffdb92'
    'tockpaste-orbit'  = '14534f 072829 effff9 39efbd 92ffde 38eabf 008976 40e2bf 00ac92 62ffdc a7ffe4'
    'tockpaste-layers' = '275bd1 0b2064 f3fbff 60bdff b3e1ff 52abff 2055cd 54baff 3378f2 86dbff c5f5ff'
    'tockpaste-spark'  = 'b51c4b 52132e fff4ee ff795c ffd1bd ff7257 d41950 ff8860 f43256 ff9664 ffe895'
    'tockpaste-graphite' = '383b40 090a0c ffffff e2e5e9 e1e4e9 b4b9c1 656b73 c5c9d0 818790 d8dce2 f4f6f9'
}
if ($Scheme -and !$schemes.Contains($Scheme)) { throw "Unknown icon scheme: $Scheme" }
$original = $schemes['tockpaste'].Split(' ')
Push-Location -LiteralPath $work
try {
    foreach ($name in $schemes.Keys) {
        if ($Scheme -and $name -ne $Scheme) { continue }
        $colors = $schemes[$name].Split(' ')
        $svg = $source
        for ($i = 0; $i -lt $original.Length; $i++) {
            $svg = $svg.Replace("#$($original[$i])", "#$($colors[$i])")
        }
        [IO.File]::WriteAllText((Join-Path $work "$name.svg"), $svg)
        $actions = foreach ($size in $sizes) {
            "export-filename:$name-$size.png;export-width:$size;export-height:$size;export-do"
        }
        & $Inkscape "$name.svg" "--actions=$($actions -join ';')"
        if ($LASTEXITCODE -ne 0) { throw "Inkscape failed for $name" }

        # ICO directory entries point at the original RGBA PNG streams.
        $buffer = [IO.MemoryStream]::new()
        $writer = [IO.BinaryWriter]::new($buffer)
        try {
            $writer.Write([uint16]0)
            $writer.Write([uint16]1)
            $writer.Write([uint16]$sizes.Length)
            $offset = 6 + 16 * $sizes.Length
            foreach ($size in $sizes) {
                $length = (Get-Item -LiteralPath "$name-$size.png").Length
                $writer.Write([byte]($size % 256))
                $writer.Write([byte]($size % 256))
                $writer.Write([uint16]0)
                $writer.Write([uint16]1)
                $writer.Write([uint16]32)
                $writer.Write([uint32]$length)
                $writer.Write([uint32]$offset)
                $offset += $length
            }
            foreach ($size in $sizes) {
                $writer.Write([IO.File]::ReadAllBytes((Join-Path $work "$name-$size.png")))
            }
            [IO.File]::WriteAllBytes((Join-Path $assets "$name.ico"), $buffer.ToArray())
            Copy-Item -LiteralPath "$name-256.png" -Destination (Join-Path $assets "$name.png") -Force
        } finally {
            $writer.Dispose()
            $buffer.Dispose()
        }
    }
} finally {
    Pop-Location
}
