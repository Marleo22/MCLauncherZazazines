# Cambia Doki en tu Bosses World por el más nuevo de Descargas y arma la
# actualización para los amigos. No sube nada: abre la página para que la subas.
param(
    [string]$Casa = "$HOME\Zazalauncher",
    [string]$Juego = "$HOME\curseforge\minecraft\Instances\Bosses World-All The Bosses",
    [string]$Descargas = "$HOME\Downloads",
    [switch]$Prueba
)
$ErrorActionPreference = 'Stop'
$ProgressPreference = 'SilentlyContinue'
$repo = 'Marleo22/MCLauncherZazazines'

if (-not (Test-Path "$Casa\zaza.privada")) { throw "No encuentro tu clave zaza.privada en $Casa" }
if (-not (Test-Path -LiteralPath "$Juego\mods")) { throw "No encuentro los mods en $Juego" }
if (-not $Prueba -and -not $env:CURSEFORGE_API_KEY) { throw 'Falta la clave de CurseForge. Cierra PowerShell, abre otra ventana e intenta de nuevo.' }

$nuevo = Get-ChildItem $Descargas -Filter 'doki-*.jar' | Sort-Object LastWriteTime | Select-Object -Last 1
if (-not $nuevo) { throw "No hay ningún doki-*.jar en $Descargas" }
$nombre = $nuevo.Name -replace ' ?\(\d+\)', ''
$viejos = @(Get-ChildItem -LiteralPath "$Juego\mods" -Filter 'doki-*.jar')
$huella = (Get-FileHash -LiteralPath $nuevo.FullName).Hash
if ($viejos.Count -eq 1 -and (Get-FileHash -LiteralPath $viejos[0].FullName).Hash -eq $huella) {
    Write-Host "Tu Bosses World ya tiene este mismo Doki: $nombre"
}

if (-not $Prueba) {
    Invoke-WebRequest -UseBasicParsing "https://github.com/$repo/releases/download/launcher-prueba/zaza-publicar.exe" -OutFile "$Casa\zaza-publicar.exe"
    Invoke-WebRequest -UseBasicParsing "https://raw.githubusercontent.com/$repo/main/paquete/paquete.json" -OutFile "$Casa\paquete.json"
}

# El anterior se guarda fuera de mods: con dos Doki, Forge no abre.
$guardado = "$Casa\doki-anterior\$(Get-Date -Format yyyyMMdd-HHmmss)"
New-Item -ItemType Directory -Force $guardado | Out-Null
$salida = "$Casa\salida-$(Get-Date -Format yyyyMMdd-HHmmss)"
try {
    foreach ($v in $viejos) { Move-Item -LiteralPath $v.FullName $guardado }
    Copy-Item -LiteralPath $nuevo.FullName "$Juego\mods\$nombre"
    Push-Location $Casa
    try { & "$Casa\zaza-publicar.exe" arma "$Casa\paquete.json" $Juego $salida } finally { Pop-Location }
    if ($LASTEXITCODE -ne 0) { throw 'No se pudo armar la actualización.' }
} catch {
    Remove-Item -LiteralPath "$Juego\mods\$nombre" -ErrorAction SilentlyContinue
    Get-ChildItem $guardado | ForEach-Object { Move-Item -LiteralPath $_.FullName "$Juego\mods" -Force }
    Write-Host 'Dejé tu Doki anterior como estaba.'
    throw
}

Write-Host ''
Write-Host "LISTO: $nombre" -ForegroundColor Green
if ($viejos) { Write-Host "Antes tenías: $($viejos.Name -join ', ')" }
Write-Host "Sube los archivos de esta carpeta: $salida"
if (-not $Prueba) {
    explorer.exe $salida
    $etiqueta = "mods-$(Get-Date -Format yyyyMMdd-HHmm)"
    Start-Process "https://github.com/$repo/releases/new?tag=$etiqueta&title=$($nombre -replace '\.jar$', '')"
}
