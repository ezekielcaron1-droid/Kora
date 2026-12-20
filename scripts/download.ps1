# Telecharge la derniere archive de distribution de Kora depuis GitHub et l'extrait
# dans le dossier courant.
#
# Usage (dans PowerShell, depuis le depot) :
#   .\scripts\download.ps1
# Sans le depot : telechargez d'abord
#   https://raw.githubusercontent.com/ezekielcaron1-droid/Kora/main/scripts/download.ps1
# relisez-le si besoin, puis executez-le localement (evitez `irm ... | iex`).
#
# Resultat : .\Kora-v<version>-win64\ contenant bin\kora.exe pret a l'emploi,
# les exemples, les applications et la documentation.
# (Le binaire n'est plus versionne dans Git : il est publie avec chaque release.)

$ErrorActionPreference = "Stop"
$version = "0.4.0"
$name = "Kora-v$version-win64"
$base = "https://github.com/ezekielcaron1-droid/Kora/releases/latest/download"
$zip = Join-Path $PWD "$name.zip"
$sha = Join-Path $PWD "$name.zip.sha256"
Write-Host "Telechargement de $base/$name.zip ..."
Invoke-WebRequest -Uri "$base/$name.zip" -OutFile $zip
try {
    Invoke-WebRequest -Uri "$base/$name.zip.sha256" -OutFile $sha
    $expected = ((Get-Content $sha -Raw).Trim() -split '\s+')[0].ToLower()
    $actual = (Get-FileHash -Path $zip -Algorithm SHA256).Hash.ToLower()
    if ($expected -ne $actual) {
        Remove-Item $zip, $sha -Force -ErrorAction SilentlyContinue
        Write-Host "SHA256 invalide : archive rejetee." -ForegroundColor Red
        exit 1
    }
    Write-Host "SHA256 verifie : $actual"
} catch {
    Write-Host "Fichier .sha256 indisponible, verification ignoree." -ForegroundColor Yellow
} finally {
    Remove-Item $sha -Force -ErrorAction SilentlyContinue
}
Write-Host "Extraction..."
Expand-Archive -Path $zip -DestinationPath "." -Force
Remove-Item $zip -Force
Write-Host ""
Write-Host "OK. Kora est dans .\$name\" -ForegroundColor Green
Write-Host "  .\$name\bin\kora.exe build mon_prog.kora -o mon_prog.exe"
