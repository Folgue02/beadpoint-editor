# Builds dist\Beadpoint-<version>-setup.exe. The version comes from Cargo.toml.
# -ExeOnly stops after building the program.
param([switch]$ExeOnly)
$ErrorActionPreference = 'Stop'
$root = Split-Path $PSScriptRoot -Parent

$found = Select-String -Path "$root\Cargo.toml" -Pattern '^version = "(\d+\.\d+\.\d+)"'
if (-not $found) { throw 'No version found in Cargo.toml' }
$version = $found.Matches[0].Groups[1].Value

if (-not $ExeOnly) {
    $places = @(
        "$env:LOCALAPPDATA\Programs\Inno Setup 6\ISCC.exe",
        "${env:ProgramFiles(x86)}\Inno Setup 6\ISCC.exe",
        "$env:ProgramFiles\Inno Setup 6\ISCC.exe"
    )
    $onPath = Get-Command ISCC.exe -ErrorAction SilentlyContinue
    if ($onPath) { $places = @($onPath.Source) + $places }
    $iscc = $places | Where-Object { Test-Path $_ } | Select-Object -First 1
    if (-not $iscc) {
        throw 'Inno Setup 6 is missing. Install it with: winget install JRSoftware.InnoSetup'
    }
}

# Build the C runtime in, so the app runs on PCs without Visual C++ installed. A separate
# target folder keeps this from rebuilding everything for normal development.
$old = $env:RUSTFLAGS
$env:RUSTFLAGS = '-C target-feature=+crt-static'
Push-Location $root
try {
    # Note a raised version in Cargo.lock; the libraries stay as they are.
    cargo update --workspace --offline
    if ($LASTEXITCODE -ne 0) { throw 'Updating Cargo.lock failed' }
    cargo build --release --locked -p cursor-app -p cursor-mcp --target-dir target\installer
    if ($LASTEXITCODE -ne 0) { throw 'The build failed' }
} finally {
    Pop-Location
    $env:RUSTFLAGS = $old
}
$exe = "$root\target\installer\release\beadpoint.exe"
$helper = "$root\target\installer\release\beadpoint-mcp.exe"
Write-Host "Built $exe"
if ($ExeOnly) { return }

& $iscc /Qp "/DAppVersion=$version" "/DSourceExe=$exe" "/DHelperExe=$helper" "$PSScriptRoot\beadpoint.iss"
if ($LASTEXITCODE -ne 0) { throw 'Making the installer failed' }
Write-Host "Installer: $root\dist\Beadpoint-$version-setup.exe"
