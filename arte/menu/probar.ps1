# Pone el menú solo en esta PC, para verlo antes de publicarlo.
$ErrorActionPreference = 'Stop'
$ProgressPreference = 'SilentlyContinue'
[Net.ServicePointManager]::SecurityProtocol = [Net.ServicePointManager]::SecurityProtocol -bor [Net.SecurityProtocolType]::Tls12
$de = 'https://raw.githubusercontent.com/Marleo22/MCLauncherZazazines/main/arte/menu'
$casa = "$env:APPDATA\Zazalauncher"
if (-not (Test-Path "$casa\juego")) { throw 'Primero instala el juego con Zazalauncher.' }
$antes = "$casa\juego\config\fancymenu\customization\tewst44.txt"
if ((Test-Path $antes) -and -not (Test-Path "$casa\menu-original.txt")) { Copy-Item $antes "$casa\menu-original.txt" }
$van = Invoke-RestMethod "$de/archivos.json"
foreach ($p in $van.PSObject.Properties) {
    $a = "$casa\juego\" + $p.Value.Replace('/', '\')
    New-Item -ItemType Directory -Force (Split-Path $a) | Out-Null
    Invoke-WebRequest -UseBasicParsing "$de/$($p.Name)" -OutFile $a
}
Write-Host 'Listo, abre el juego' -ForegroundColor Green
