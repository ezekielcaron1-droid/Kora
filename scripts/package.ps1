# Fabrique l'archive de distribution Windows :
#   release\Kora-v<version>-win64.zip  (+ fichier .sha256)
# Contenu : bin\kora.exe, examples\, apps\, docs\, README, LICENSE, CHANGELOG, BENCHMARKS.
#
# Usage :  .\scripts\package.ps1

$ErrorActionPreference = "Stop"
$root = Split-Path -Parent $PSScriptRoot
Set-Location $root

$version = "0.1.0"
if (Test-Path "$root\kora\Cargo.toml") {
    $m = Select-String -Path "$root\kora\Cargo.toml" -Pattern '^version\s*=\s*"([^"]+)"' | Select-Object -First 1
    if ($m) { $version = $m.Matches[0].Groups[1].Value }
}

if (-not (Test-Path "$root\bin\kora.exe")) {
    Write-Host "Fichier manquant : bin\kora.exe. Lancez d'abord scripts\build.ps1." -ForegroundColor Red
    exit 1
}

$stage = Join-Path $env:TEMP ("kora_pkg_" + [guid]::NewGuid().ToString("N").Substring(0, 8))
$pkg = Join-Path $stage "Kora-v$version-win64"
New-Item -ItemType Directory -Force -Path "$pkg\bin", "$pkg\apps" | Out-Null

Copy-Item "$root\bin\kora.exe" "$pkg\bin\" -Force
Copy-Item "$root\bin\README.md" "$pkg\bin\README.md" -Force
Copy-Item "$root\README.md", "$root\LICENSE", "$root\CHANGELOG.md", "$root\BENCHMARKS.md" "$pkg\" -Force
Copy-Item "$root\examples" "$pkg\examples" -Recurse -Force
Copy-Item "$root\docs" "$pkg\docs" -Recurse -Force
Copy-Item "$root\apps\*.kora" "$pkg\apps\" -Force

$outDir = "$root\release"
New-Item -ItemType Directory -Force -Path $outDir | Out-Null
$zipPath = Join-Path $outDir "Kora-v$version-win64.zip"
if (Test-Path $zipPath) { Remove-Item $zipPath -Force }
Compress-Archive -Path "$pkg\*" -DestinationPath $zipPath -CompressionLevel Optimal
$hash = (Get-FileHash -Path $zipPath -Algorithm SHA256).Hash.ToLower()
"$hash  Kora-v$version-win64.zip" | Set-Content -Path "$zipPath.sha256" -Encoding ascii
Remove-Item $stage -Recurse -Force

$sizeKb = [math]::Round((Get-Item $zipPath).Length / 1KB, 1)
Write-Host "Archive creee : release\Kora-v$version-win64.zip ($sizeKb Ko)" -ForegroundColor Green
Write-Host "SHA256 : $hash"
