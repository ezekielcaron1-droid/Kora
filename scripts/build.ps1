# Construit Kora depuis les sources :
#   1. compile le compilateur (Rust) -> kora\target\release\kora.exe
#   2. copie le compilateur dans bin\kora.exe
#
# Usage :  .\scripts\build.ps1      (ou double-clic sur build.bat a la racine)
# Prerequis : Rust (https://rustup.rs). Sans Rust, telechargez kora.exe depuis les releases :
#   https://github.com/ezekielcaron1-droid/Kora/releases/latest/download/kora.exe

$ErrorActionPreference = "Stop"
$root = Split-Path -Parent $PSScriptRoot
Set-Location $root

if (-not (Get-Command cargo -ErrorAction SilentlyContinue)) {
    Write-Host "cargo (Rust) est introuvable." -ForegroundColor Yellow
    Write-Host "  - Pour compiler depuis les sources : installez Rust depuis https://rustup.rs puis relancez ce script."
    Write-Host "  - Pour utiliser Kora sans rien compiler : https://github.com/ezekielcaron1-droid/Kora/releases/latest/download/kora.exe"
    exit 1
}

Write-Host "[1/2] Compilation du compilateur Kora (cargo build --release)..." -ForegroundColor Cyan
cargo build --release --manifest-path "$root\kora\Cargo.toml"
if ($LASTEXITCODE -ne 0) { Write-Host "cargo build a echoue." -ForegroundColor Red; exit $LASTEXITCODE }

New-Item -ItemType Directory -Force -Path "$root\bin" | Out-Null
Copy-Item "$root\kora\target\release\kora.exe" "$root\bin\kora.exe" -Force
Write-Host "[2/2] Compilateur copie dans bin\kora.exe" -ForegroundColor Cyan

Write-Host ""
Write-Host "OK. Binaire pret :" -ForegroundColor Green
Write-Host "  bin\kora.exe     (compilateur : kora build / run / check / fmt / ast / cost)"
