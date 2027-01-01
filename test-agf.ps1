param([string]$GamesRoot = $env:MODERN_AOI_GAMES_ROOT,
    [string[]]$Games = ($env:MODERN_AOI_GAMES -split ';'),
    [string]$HashManifest)
$ErrorActionPreference = 'Stop'
$Games = @($Games | ForEach-Object { $_.Trim() } | Where-Object { $_ })
if ([string]::IsNullOrWhiteSpace($GamesRoot) -or !$Games) {
    throw 'Usage: .\test-agf.ps1 -GamesRoot <directory> -Games sample,other or set MODERN_AOI_GAMES_ROOT and MODERN_AOI_GAMES (semicolon-separated).'
}
$root = (Resolve-Path -LiteralPath $GamesRoot).ProviderPath
# Optional local .psd1: Anchors maps game to decoder folder, Hashes maps
# 'folder/file.dll' to SHA-256, Synthesis names the optional synthesis folder.
$manifest = if ($HashManifest) { Import-PowerShellDataFile -LiteralPath $HashManifest } else { @{} }
$hashes = @{}
$catalog = @'
import json, pathlib, sys, tomllib
files = {}
for path in pathlib.Path(sys.argv[1]).glob("*.toml"):
    profile = tomllib.loads(path.read_text(encoding="utf-8"))
    for edition in profile["editions"]:
        for item in edition.get("certified_files", []):
            files[profile["id"] + "/" + item["name"]] = item["sha256"]
print(json.dumps(files))
'@ | python - "$PSScriptRoot/profiles"
if ($LASTEXITCODE) { throw 'Reading profile hashes requires Python 3.11 or newer.' }
($catalog | ConvertFrom-Json).PSObject.Properties | ForEach-Object { $hashes[$_.Name] = $_.Value }
foreach ($key in $manifest.Hashes.Keys) { $hashes[$key] = $manifest.Hashes[$key] }
function Copy-ReferenceModule([string]$Relative, [string]$Destination) {
    if (!$hashes[$Relative] -or $hashes[$Relative] -notmatch '^[0-9a-f]{64}$') { throw "Missing trusted hash for $Relative. Supply -HashManifest <file.psd1>." }
    Copy-Item -LiteralPath (Join-Path $root $Relative) -Destination $Destination
    if ((Get-FileHash -LiteralPath $Destination -Algorithm SHA256).Hash -ne $hashes[$Relative]) {
        throw "Unexpected reference DLL build: $Relative"
    }
}
Push-Location $PSScriptRoot
try {
    cargo build --locked --release -p probe --target i686-pc-windows-msvc
    if ($LASTEXITCODE) { throw 'x86 build failed' }
    $out = (New-Item -Force -ItemType Directory target/agf-check).FullName
    $totalImages = $totalPixels = 0L
    foreach ($game in $Games) {
        if ($game -notmatch '^[A-Za-z0-9_-]+$') { throw 'Invalid game directory name' }
        $source = Join-Path $root $game
        $anchor = if ($manifest.Anchors -and $manifest.Anchors[$game]) { $manifest.Anchors[$game] } else { $game }
        $stage = New-Item -ItemType Directory -Path (Join-Path $out ([guid]::NewGuid().ToString()))
        try {
            Copy-Item -LiteralPath 'target/i686-pc-windows-msvc/release/probe.exe' -Destination $stage.FullName
            foreach ($dll in 'PgsvTd.dll','pgsv.dll') {
                Copy-ReferenceModule "$anchor/$dll" (Join-Path $stage.FullName $dll)
            }
            if ($hashes["$anchor/Aoi5.dll"]) {
                if (!$manifest.Synthesis) { throw 'Supply -HashManifest with a Synthesis folder and its PgsvTd.dll hash for this decoder.' }
                Copy-ReferenceModule "$anchor/Aoi5.dll" (Join-Path $stage.FullName 'Aoi5.dll')
            }
            if ($manifest.Synthesis -and $hashes["$anchor/Aoi5.dll"]) {
                Copy-ReferenceModule "$($manifest.Synthesis)/PgsvTd.dll" (Join-Path $stage.FullName 'synthesis.dll')
            }
            Push-Location $stage.FullName
            try {
                Write-Host "Checking $game"
                $rows = ./probe.exe agf $source
                if ($LASTEXITCODE) { throw "$game failed ($LASTEXITCODE)" }
                $report = @("archive`tversion`timages`tpixels`treferences`ttiled") + $rows
                $report | Set-Content -Encoding utf8 (Join-Path $out "$game.tsv")
                foreach ($entry in ($report | ConvertFrom-Csv -Delimiter "`t")) {
                    $totalImages += [long]$entry.images
                    $totalPixels += [long]$entry.pixels
                }
            } finally { Pop-Location }
        } finally {
            if ($stage.Parent.FullName -eq $out) { Remove-Item -LiteralPath $stage.FullName -Recurse -Force }
        }
    }
    Write-Host "Matched $totalImages images, $totalPixels pixels"
} finally { Pop-Location }
