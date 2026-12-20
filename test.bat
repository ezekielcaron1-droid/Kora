@echo off
rem Lance la suite de tests de Kora (ajoutez -Bench ou -All pour les benchmarks)
powershell -NoProfile -ExecutionPolicy Bypass -File "%~dp0scripts\test.ps1" %*
if errorlevel 1 (
  echo.
  echo Des tests ont echoue.
  exit /b 1
)
