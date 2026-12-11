# Verificación completa: formato, lints y tests (Definition of Done).
$ErrorActionPreference = "Stop"
cargo fmt --all -- --check; if ($LASTEXITCODE) { exit 1 }
cargo clippy --workspace --all-targets -- -D warnings; if ($LASTEXITCODE) { exit 1 }
cargo test --workspace; if ($LASTEXITCODE) { exit 1 }
Write-Host "OK: fmt + clippy + test" -ForegroundColor Green
