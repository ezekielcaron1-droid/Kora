# Telecharge la derniere version de Kora depuis GitHub et l'extrait dans le dossier courant.
#
# Usage (dans PowerShell, depuis le depot) :
#   .\scripts\download.ps1
# Sans le depot : telechargez d'abord
#   https://raw.githubusercontent.com/ezekielcaron1-droid/Kora/main/scripts/download.ps1
# relisez-le si besoin, puis executez-le localement (evitez `irm ... | iex`).
#
# Resultat : .\Kora-main\ contenant bin\kora.exe pret a l'emploi,
# le code source complet (kora\), les exemples, les tests et les benchmarks.

$ErrorActionPreference = "Stop"
$url = "https://github.com/ezekielcaron1-droid/Kora/archive/refs/heads/main.zip"
$zip = Join-Path $PWD "Kora-main.zip"
Write-Host "Telechargement de $url ..."
Invoke-WebRequest -Uri $url -OutFile $zip
Write-Host "Extraction..."
Expand-Archive -Path $zip -DestinationPath "." -Force
Remove-Item $zip -Force
Write-Host ""
Write-Host "OK. Kora est dans .\Kora-main\" -ForegroundColor Green
Write-Host "  .\Kora-main\bin\kora.exe build mon_prog.kora -o mon_prog.exe"
