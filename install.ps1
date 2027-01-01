$ErrorActionPreference = "Stop"

$Repo = "sageajnz-create/Grid-Browser"
$SetupUrl = "https://github.com/$Repo/releases/latest/download/GridSetup.exe"
$OutFile = Join-Path $env:TEMP "GridSetup.exe"

Write-Host "=== Grid One-Step Installer (Windows) ===" -ForegroundColor Yellow
Write-Host "Downloading GridSetup.exe..." -ForegroundColor Cyan
Invoke-WebRequest -Uri $SetupUrl -OutFile $OutFile -UseBasicParsing

Write-Host "Launching Grid Setup..." -ForegroundColor Green
Start-Process -FilePath $OutFile
