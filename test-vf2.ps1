param([string]$GamesRoot = $env:MODERN_AOI_GAMES_ROOT,
    [string[]]$Games = ($env:MODERN_AOI_GAMES -split ';'))
$ErrorActionPreference = 'Stop'
$Games = @($Games | ForEach-Object { $_.Trim() } | Where-Object { $_ })
if ([string]::IsNullOrWhiteSpace($GamesRoot) -or !$Games) {
    throw 'Usage: .\test-vf2.ps1 -GamesRoot <directory> -Games sample,other or set MODERN_AOI_GAMES_ROOT and MODERN_AOI_GAMES (semicolon-separated).'
}
$paths = $Games | ForEach-Object { Join-Path $GamesRoot $_ }
cargo run --locked -p aoi-assets -- verify-vf2 @paths
if ($LASTEXITCODE) { throw 'VF2 verification failed' }
