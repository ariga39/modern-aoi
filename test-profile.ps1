param([string]$GameDir = $env:MODERN_AOI_GAME_DIR,
    [ValidateSet('adm40','adm41')][string]$Engine,
    [switch]$SkipImages)
$ErrorActionPreference='Stop'
if ([string]::IsNullOrWhiteSpace($GameDir) -or !$Engine) {
    throw 'Usage: .\test-profile.ps1 -GameDir <directory> -Engine adm40|adm41 (or set MODERN_AOI_GAME_DIR for the directory).'
}
$source = (Resolve-Path -LiteralPath $GameDir).ProviderPath
$adm = $Engine.ToLowerInvariant()
$Game = if ($adm -eq 'adm41') { 'green' } else { 'sounan' }
$target='i686-pc-windows-msvc'
$stage=New-Item -ItemType Directory -Force "$PSScriptRoot/target/probe-evidence/$Game/stage"
$previous=@{}
Push-Location $PSScriptRoot
try {
    cargo build --locked --target $target --release -p $adm -p probe --features "$adm/context-probe"
    if ($LASTEXITCODE) { throw 'x86 build failed' }
    $original = if (Test-Path -LiteralPath "$source/adm_backup.dll" -PathType Leaf) { "$source/adm_backup.dll" } else { "$source/$adm.dll" }
    Copy-Item -LiteralPath $original -Destination "$stage/adm_backup.dll"
    Get-ChildItem -LiteralPath $source -File -Filter '*.dll' | Where-Object Name -NotLike 'adm*.dll' | Copy-Item -Destination $stage
    Copy-Item "target/$target/release/$adm.dll","target/$target/release/probe.exe" $stage
    cargo build --locked --target $target --release -p $adm
    if ($LASTEXITCODE) { throw 'production proxy build failed' }
    Set-Location $stage
    foreach ($key in 'PROBE','HD_DIR','DUMP_DIR','DIAG_DIR','DUMP_FRAME','FONT','TEXT_MAP') {
        $key="MODERN_AOI_$key"
        $previous[$key]=[Environment]::GetEnvironmentVariable($key)
    }
    $env:MODERN_AOI_PROBE=$Game
    $env:MODERN_AOI_HD_DIR=$stage.FullName
    $env:MODERN_AOI_DIAG_DIR="$stage/diag"
    $env:MODERN_AOI_DUMP_FRAME='1'
    if ($SkipImages) { .\probe.exe } else { .\probe.exe $source }
    if ($LASTEXITCODE) { throw "$Game probe failed with $LASTEXITCODE" }
    $metrics = Import-Csv "$stage/diag/diag.tsv" -Delimiter "`t"
    $required = 'translation_hit_context','ipf_read_tracked','hd_hit_by_path','wrapped_lines','fitted_lines','present_d3d11','resize_buffers','present_fallback','present_gdi','cell_translation_hits','translation_hits','set_font_cell_calls','logical_client_calls'
    if ($Game -eq 'sounan') { $required += 'hd_display3_calls','draw_text_ex_calls','scratch_dc_calls' }
    else { $required += 'ext_text_calls' }
    foreach ($key in $required) {
        if (-not ($metrics | Where-Object { $_.metric -eq $key -and [int]$_.value -gt 0 })) { throw "No telemetry for $key" }
    }
    if (-not ($metrics | Where-Object { $_.metric -eq 'overflow' -and $_.value -eq '0' })) { throw 'Text overflow' }
} finally {
    foreach ($key in $previous.Keys) { [Environment]::SetEnvironmentVariable($key,$previous[$key]) }
    Pop-Location
}
