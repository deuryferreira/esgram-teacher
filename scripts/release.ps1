# Release reproducible de ESGRAM: verifica, compila, regenera el diccionario (con hash fijado),
# empaqueta el instalador y escribe dist\SHA256SUMS.txt.
#   .\scripts\release.ps1                # completo
#   .\scripts\release.ps1 -SkipChecks    # omite fmt/clippy/tests (solo para iterar)
#   .\scripts\release.ps1 -AllowDirty    # permite árbol git con cambios (solo para pruebas)
#   .\scripts\release.ps1 -UpdateHash    # acepta un diccionario nuevo y actualiza data\es-419\esgdict.sha256
param([switch]$SkipChecks, [switch]$AllowDirty, [switch]$UpdateHash)
$ErrorActionPreference = "Stop"
Set-Location (Split-Path $PSScriptRoot -Parent)
function Step($t) { Write-Host "`n== $t" -ForegroundColor Cyan }
function Run([scriptblock]$b) { & $b; if ($LASTEXITCODE) { throw "falló: $b" } }

# Versión: una sola fuente ([workspace.package] en Cargo.toml).
$ws = (Get-Content Cargo.toml -Raw) -replace '(?s).*\[workspace\.package\]\s*version\s*=\s*"([^"]+)".*', '$1'
if ($ws -notmatch '^\d+\.\d+\.\d+$') { throw "no se pudo leer la versión de Cargo.toml" }
$tauri = (Get-Content app\tauri.conf.json -Raw | ConvertFrom-Json).version
if ($tauri -ne $ws) { throw "tauri.conf.json ($tauri) no coincide con Cargo.toml ($ws)" }
Write-Host "Versión $ws"

if (-not $AllowDirty -and (git status --porcelain)) { throw "el árbol git tiene cambios; haz commit o usa -AllowDirty" }

if (-not $SkipChecks) { Step "fmt + clippy + tests"; Run { .\check.ps1 } }

Step "Binarios (release)"
Run { cargo build --release -p esgram-desktop -p esgram-cli }
Push-Location app
try { Run { npx tauri build --no-bundle } } finally { Pop-Location }

Step "Diccionario"
if (-not (Test-Path data\build\rla-es)) { Run { cargo run -q --release -p esgram-dict-tools --bin esgram-dict -- fetch } }
Run { cargo run -q --release -p esgram-dict-tools --bin esgram-dict -- build }
$dict = "data\build\es-419.esgdict"
$hash = (Get-FileHash $dict -Algorithm SHA256).Hash.ToLower()
$pinned = ((Get-Content data\es-419\esgdict.sha256 -Raw).Trim() -split '\s+')[0]
if ($UpdateHash) { "$hash  es-419.esgdict" | Set-Content data\es-419\esgdict.sha256 -Encoding ascii; $pinned = $hash }
if ($hash -ne $pinned) { throw "el diccionario cambió (sha256 $hash, esperado $pinned). Revísalo y usa -UpdateHash si es intencionado." }
Write-Host "es-419.esgdict sha256 $hash (coincide)"

Step "Instalador"
$iscc = @("$env:ProgramFiles\Inno Setup 6\ISCC.exe", "${env:ProgramFiles(x86)}\Inno Setup 6\ISCC.exe", "$env:LOCALAPPDATA\Programs\Inno Setup 6\ISCC.exe") | Where-Object { Test-Path $_ } | Select-Object -First 1
if (-not $iscc) { throw "no se encontró Inno Setup 6 (ISCC.exe)" }
Run { & $iscc "/DAppVersion=$ws" installer\esgram.iss }

Step "Sumas de verificación"
$setup = "dist\ESGRAM-$ws-setup.exe"
$sum = (Get-FileHash $setup -Algorithm SHA256).Hash.ToLower()
"$sum  ESGRAM-$ws-setup.exe" | Set-Content dist\SHA256SUMS.txt -Encoding ascii
Write-Host "$setup`n$sum" -ForegroundColor Green
