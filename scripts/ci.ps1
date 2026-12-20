# Local mirror of .github/workflows/ci.yml
$ErrorActionPreference = "Stop"
if (Test-Path "$env:USERPROFILE\.cargo\bin") {
    $env:PATH = "$env:USERPROFILE\.cargo\bin;" + $env:PATH
}

Write-Host ">>> cargo fmt --all -- --check"
cargo fmt --all -- --check
if ($LASTEXITCODE -ne 0) { exit $LASTEXITCODE }

Write-Host ">>> cargo clippy --all-targets -- -D warnings"
cargo clippy --all-targets -- -D warnings
if ($LASTEXITCODE -ne 0) { exit $LASTEXITCODE }

Write-Host ">>> cargo build"
cargo build
if ($LASTEXITCODE -ne 0) { exit $LASTEXITCODE }

Write-Host ">>> cargo test"
cargo test
if ($LASTEXITCODE -ne 0) { exit $LASTEXITCODE }

Write-Host "CI_PASS"
