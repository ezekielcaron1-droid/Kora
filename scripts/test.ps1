# Lance la suite de tests de Kora.
#
# Usage :
#   .\scripts\test.ps1            tests fonctionnels (batteries, typage, audit securite, differentiel natif/VM)
#   .\scripts\test.ps1 -Bench     ajoute les benchmarks (necessite rustc pour la reference Rust)
#   .\scripts\test.ps1 -All       tout (tests + benchmarks)
#
# Prerequis : Python 3.10+. Le compilateur est cherche dans kora\target\release\kora.exe
# puis dans bin\kora.exe (telechargeable depuis les releases GitHub).

param(
    [switch]$Bench,
    [switch]$All
)

$ErrorActionPreference = "Continue"
$root = Split-Path -Parent $PSScriptRoot
Set-Location $root
$env:PYTHONIOENCODING = "utf-8"

if (-not (Get-Command python -ErrorAction SilentlyContinue)) {
    Write-Host "python est introuvable. Installez Python 3.10+ (https://www.python.org/downloads/)." -ForegroundColor Red
    exit 1
}

$failed = @()
$tests = @("tests\test_batteries.py", "tests\test_typecheck.py", "tests\security_audit.py", "tests\test_differential.py")
foreach ($t in $tests) {
    Write-Host ""
    Write-Host "=== $t ===" -ForegroundColor Cyan
    python $t
    if ($LASTEXITCODE -ne 0) { $failed += $t }
}

if ($Bench -or $All) {
    $benches = @(
        "bench\run_bench.py",
        "bench\run_academic_bench.py",
        "bench\run_more_bench.py",
        "bench\run_stress.py",
        "bench\run_big_app.py",
        "bench\run_real_coding.py"
    )
    foreach ($b in $benches) {
        Write-Host ""
        Write-Host "=== $b ===" -ForegroundColor Cyan
        python $b
        if ($LASTEXITCODE -ne 0) { $failed += $b }
    }
}

Write-Host ""
if ($failed.Count -eq 0) {
    Write-Host "TOUT EST PASS (0 echec)" -ForegroundColor Green
    exit 0
} else {
    Write-Host ("ECHECS : " + ($failed -join ", ")) -ForegroundColor Red
    exit 1
}
