param([string]$GamesRoot = $env:MODERN_AOI_GAMES_ROOT)
$ErrorActionPreference = 'Stop'
$target = 'i686-pc-windows-msvc'
if ([string]::IsNullOrWhiteSpace($GamesRoot)) {
    throw 'Usage: .\test.ps1 -GamesRoot <parent directory> or set MODERN_AOI_GAMES_ROOT.'
}
$game = (Resolve-Path -LiteralPath (Join-Path $GamesRoot 'dragon')).ProviderPath
$previous = $env:MODERN_AOI_HD_DIR, $env:MODERN_AOI_DUMP_DIR, $env:MODERN_AOI_DUMP_FRAME
$oldDiag = $env:MODERN_AOI_DIAG_DIR
Push-Location $PSScriptRoot
try {
    cargo test --locked --target $target -p adm41
    if ($LASTEXITCODE) { throw 'coordinate tests failed' }
    cargo build --locked --release --target $target -p adm41 -p probe --features adm41/context-probe
    if ($LASTEXITCODE) { throw 'x86 build failed' }
    $out = New-Item -ItemType Directory -Force target/probe-evidence/dragon
    cargo run --release --locked -p aoi-assets -- pack2x $game "$out/hd"
    if ($LASTEXITCODE) { throw 'sample pack failed' }
    $stage = New-Item -ItemType Directory -Force "$out/stage"
    $original = if (Test-Path -LiteralPath "$game/adm_backup.dll" -PathType Leaf) { "$game/adm_backup.dll" } else { "$game/adm41.dll" }
    Copy-Item -LiteralPath $original -Destination "$stage/adm_backup.dll"
    Copy-Item -LiteralPath "$game/ipf33.dll" -Destination $stage
    Copy-Item "target/$target/release/adm41.dll","target/$target/release/probe.exe" $stage
    # Only the staged DLL should expose the synthetic event producer.
    cargo build --locked --release --target $target -p adm41
    if ($LASTEXITCODE) { throw 'production proxy build failed' }
    foreach ($dll in 'AGS.dll','AoiLib.dll','AoiOgg.dll','sdw40.dll','ovd10.dll') {
        Copy-Item -LiteralPath "$game/$dll" -Destination $stage
    }
    $env:MODERN_AOI_DIAG_DIR = "$out/diag"
    Set-Location $stage
    $env:MODERN_AOI_HD_DIR = "$out/hd"
    $env:MODERN_AOI_DUMP_DIR = $out.FullName
    $env:MODERN_AOI_DUMP_FRAME = '1'
    $movie = Join-Path $stage 'dragon.avi'
    [IO.File]::Copy("$game/dragon.avi", $movie)
    try {
        .\probe.exe $game
        if ($LASTEXITCODE) { throw "probe failed with $LASTEXITCODE" }
    } finally {
        Remove-Item -LiteralPath $movie
    }
    python "$PSScriptRoot/tools/diff_pair.py" "$out/frame-1x.png" "$out/frame-2x.png" --mae 2 --block 5
    if ($LASTEXITCODE) { throw 'frame regression' }
    $stats = Import-Csv "$out/diag/diag.tsv" -Delimiter "`t"
    foreach ($key in 'translation_hit_context','translation_stale_source','ipf_read_tracked','hd_hit_by_path','wrapped_lines','fitted_lines','present_d3d11','resize_buffers','present_fallback','present_gdi','dialog_cp932','built_partial_hit','built_full_hit','hd_hit','translation_hits','cell_translation_hits','ext_text_calls','set_font_cell_calls') {
        if (-not ($stats | Where-Object { $_.metric -eq $key -and [int]$_.value -gt 0 })) { throw "no telemetry for $key" }
    }
    if (-not ($stats | Where-Object { $_.metric -eq 'overflow' -and $_.value -eq '0' })) { throw 'Text overflow' }
} finally {
    $env:MODERN_AOI_DIAG_DIR = $oldDiag
    $env:MODERN_AOI_HD_DIR, $env:MODERN_AOI_DUMP_DIR, $env:MODERN_AOI_DUMP_FRAME = $previous
    Pop-Location
}
