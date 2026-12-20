@echo off
rem Construit Kora depuis les sources (compilateur Rust) -> bin\
powershell -NoProfile -ExecutionPolicy Bypass -File "%~dp0scripts\build.ps1" %*
if errorlevel 1 (
  echo.
  echo ECHEC de la compilation.
  exit /b 1
)
