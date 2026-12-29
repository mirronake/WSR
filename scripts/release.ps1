param([string]$Key = (Join-Path $HOME '.wsr\update.key'))
$ErrorActionPreference = 'Stop'
$root = Split-Path $PSScriptRoot
Push-Location $root
$flags = $env:CARGO_ENCODED_RUSTFLAGS
try {
    $env:CARGO_ENCODED_RUSTFLAGS = "-Ctarget-feature=+crt-static$([char]0x1F)--remap-path-prefix=$HOME=~"
    cargo build --release --locked
    if ($LASTEXITCODE) { throw 'cargo build failed' }
    $target = if ($env:CARGO_TARGET_DIR) { $env:CARGO_TARGET_DIR } else { Join-Path $root 'target' }
    $text = [Text.Encoding]::ASCII.GetString([IO.File]::ReadAllBytes((Join-Path $target 'release\wsr.exe')))
    if ($text -match 'VCRUNTIME\d+\.dll') { throw 'wsr.exe needs the VC++ Redistributable: crt-static is off' }
    if ($text.Contains($HOME)) { throw "wsr.exe contains $HOME" }
    New-Item -ItemType Directory -Force dist | Out-Null
    Copy-Item (Join-Path $target 'release\wsr.exe') 'dist\WSR-Setup.exe' -Force
    Remove-Item 'dist\latest.txt' -ErrorAction SilentlyContinue
    if (Test-Path $Key) {
        $version = (Get-Item 'dist\WSR-Setup.exe').VersionInfo.ProductVersion
        & "$PSScriptRoot\sign.ps1" -Setup "$root\dist\WSR-Setup.exe" -Version $version -Key $Key -Out "$root\dist\latest.txt"
    }
    Get-ChildItem dist -File | Where-Object Extension -in '.exe', '.txt' | Select-Object Name, Length
} finally { $env:CARGO_ENCODED_RUSTFLAGS = $flags; Pop-Location }
