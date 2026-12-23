# =============================================================================
# AeroWall v1.2.0 — Reproducible Windows x64 Release Builder
# Produces:
#   - dist/AeroWall-v1.2.0-win64/                 (staged release folder)
#   - dist/AeroWall-v1.2.0-win64-portable.zip     (portable archive)
#   - dist/AeroWall-v1.2.0-win64-setup.exe        (optional, if Inno Setup 6 is installed)
#   - dist/SHA256SUMS.txt                         (SHA-256 checksums)
# =============================================================================

$ErrorActionPreference = 'Stop'
$ProgressPreference = 'SilentlyContinue'

$RepoRoot = Resolve-Path (Join-Path $PSScriptRoot '..')
Set-Location $RepoRoot

$Version = '1.2.0'
$DistDir = Join-Path $RepoRoot 'dist'
$StageName = "AeroWall-v$Version-win64"
$StageDir = Join-Path $DistDir $StageName
$ZipPath = Join-Path $DistDir "$StageName-portable.zip"
$SumsPath = Join-Path $DistDir 'SHA256SUMS.txt'

Write-Host "[1/5] Building AeroWall v$Version release binaries (aerowall-engine + aerowall-studio)..." -ForegroundColor Cyan

$LinkCmd = Get-Command link.exe -ErrorAction SilentlyContinue
$VcvarsPath = 'C:\Program Files (x86)\Microsoft Visual Studio\2022\BuildTools\VC\Auxiliary\Build\vcvars64.bat'

if ($null -eq $LinkCmd -and (Test-Path $VcvarsPath)) {
    Write-Host "      Loading VS 2022 Build Tools x64 environment..."
    cmd /c "`"$VcvarsPath`" >nul && cargo build --release -p aerowall-engine -p aerowall-studio"
    if ($LASTEXITCODE -ne 0) {
        throw "cargo build --release failed with exit code $LASTEXITCODE"
    }
} else {
    cargo build --release -p aerowall-engine -p aerowall-studio
    if ($LASTEXITCODE -ne 0) {
        throw "cargo build --release failed with exit code $LASTEXITCODE"
    }
}

Write-Host "[2/5] Staging release folder at $StageDir..." -ForegroundColor Cyan
if (Test-Path $StageDir) {
    Remove-Item -Recurse -Force $StageDir
}
New-Item -ItemType Directory -Force -Path $StageDir | Out-Null

$ReleaseTarget = Join-Path $RepoRoot 'target\release'
Copy-Item (Join-Path $ReleaseTarget 'aerowall-engine.exe') $StageDir
Copy-Item (Join-Path $ReleaseTarget 'aerowall-studio.exe') $StageDir
Copy-Item (Join-Path $RepoRoot 'README.md') $StageDir
Copy-Item (Join-Path $RepoRoot 'docs\USER_GUIDE.md') $StageDir
Copy-Item (Join-Path $RepoRoot 'docs\RELEASE_NOTES_v1.0.0.md') $StageDir

Write-Host "[3/5] Creating portable archive $ZipPath..." -ForegroundColor Cyan
if (Test-Path $ZipPath) {
    Remove-Item -Force $ZipPath
}
Compress-Archive -Path (Join-Path $StageDir '*') -DestinationPath $ZipPath -CompressionLevel Optimal

Write-Host "[4/5] Checking for Inno Setup 6 (ISCC.exe)..." -ForegroundColor Cyan
$Iscc = Get-Command iscc -ErrorAction SilentlyContinue | Select-Object -ExpandProperty Source
if (-not $Iscc -and (Test-Path 'C:\Program Files (x86)\Inno Setup 6\ISCC.exe')) {
    $Iscc = 'C:\Program Files (x86)\Inno Setup 6\ISCC.exe'
}

$SetupPath = Join-Path $DistDir "$StageName-setup.exe"
if ($Iscc) {
    Write-Host "      Compiling Per-User Inno Setup installer via $Iscc..."
    & $Iscc (Join-Path $RepoRoot 'packaging\aerowall.iss')
    if ($LASTEXITCODE -ne 0) {
        throw "ISCC.exe failed with exit code $LASTEXITCODE"
    }
} else {
    Write-Host "      ISCC.exe not found; skipped .exe installer compilation." -ForegroundColor Yellow
    Write-Host "      To build the installer later, install Inno Setup 6 and run:" -ForegroundColor Yellow
    Write-Host "        `"C:\Program Files (x86)\Inno Setup 6\ISCC.exe`" packaging\aerowall.iss"
}

Write-Host "[5/5] Generating SHA-256 checksums at $SumsPath..." -ForegroundColor Cyan
$FilesToHash = @(
    (Join-Path $StageDir 'aerowall-engine.exe'),
    (Join-Path $StageDir 'aerowall-studio.exe'),
    $ZipPath
)
if (Test-Path $SetupPath) {
    $FilesToHash += $SetupPath
}

$HashLines = foreach ($f in $FilesToHash) {
    $h = Get-FileHash -Path $f -Algorithm SHA256
    $rel = $f.Substring($DistDir.Length + 1).Replace('\', '/')
    "$($h.Hash.ToLowerInvariant())  $rel"
}
$HashLines | Set-Content -Path $SumsPath -Encoding Ascii

Write-Host ""
Write-Host "AeroWall v$Version release artifacts ready in $DistDir" -ForegroundColor Green
Get-Content $SumsPath
