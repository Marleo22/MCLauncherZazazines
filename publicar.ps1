# Publica cambios de mods para los jugadores sin tener el modpack.
# Sin -Publicar solo arma y muestra el cambio. Guía: docs/publicar-desde-el-servidor.md
param(
    [string[]]$Propio = @(),
    [string[]]$Pon = @(),
    [string[]]$Quita = @(),
    [string[]]$Novedad = @(),
    [string]$Modpack,
    [switch]$Menu,
    [switch]$Launcher,
    [switch]$Publicar,
    [string]$Casa = "$HOME\Zazalauncher",
    [string]$Lista
)
$ErrorActionPreference = 'Stop'
$ProgressPreference = 'SilentlyContinue'
[Net.ServicePointManager]::SecurityProtocol = [Net.ServicePointManager]::SecurityProtocol -bor [Net.SecurityProtocolType]::Tls12
$repo = 'Marleo22/MCLauncherZazazines'
$ultima = "https://github.com/$repo/releases/latest/download"

if (-not (Test-Path -LiteralPath "$Casa\zaza.privada")) { throw "Falta zaza.privada en $Casa" }
if ($Publicar) {
    if (-not (Get-Command gh -ErrorAction SilentlyContinue)) { throw 'Falta GitHub CLI: winget install GitHub.cli' }
    gh auth status --hostname github.com
    if ($LASTEXITCODE -ne 0) { throw 'Falta entrar a GitHub: gh auth login' }
}

# GitHub a veces responde que está saturado.
function Trae($hazlo) {
    for ($i = 1; ; $i++) {
        try { return & $hazlo } catch { if ($i -ge 5) { throw } }
        Start-Sleep (5 * $i)
    }
}

$paquete = Trae { Invoke-RestMethod "https://raw.githubusercontent.com/$repo/main/paquete/paquete.json" }
$delServidor = $paquete.solo_servidor | ForEach-Object { ($_ -replace '^mods/', '') -replace '-\d.*$', '' }
$argumentos = @()
foreach ($j in $Propio + $Pon) {
    $f = Get-Item -LiteralPath $j
    if ($delServidor -contains ($f.Name -replace '-\d.*$', '')) { throw "$($f.Name) es solo del servidor: no va a los jugadores." }
    $argumentos += $(if ($Propio -contains $j) { '--propio' } else { '--pon' }), $f.FullName
}
foreach ($q in $Quita) { $argumentos += '--quita', $q }
if ($Modpack) { $argumentos += '--modpack', $Modpack }
foreach ($n in $Novedad) {
    if ($n.Contains('"')) { throw 'La novedad no puede llevar comillas dobles.' }
    $argumentos += '--novedad', $n
}

$marca = Get-Date -Format yyyyMMdd-HHmmss
$taller = "$Casa\publicaciones\$marca"
New-Item -ItemType Directory -Force $taller | Out-Null
if ($Menu) {
    $de = "https://raw.githubusercontent.com/$repo/main/arte/menu"
    $van = Trae { Invoke-RestMethod "$de/archivos.json" }
    foreach ($p in $van.PSObject.Properties) {
        $a = "$taller\$($p.Name)"
        Trae { Invoke-WebRequest -UseBasicParsing "$de/$($p.Name)" -OutFile $a }
        $argumentos += '--archivo', "$($p.Value)=$a"
    }
}
if ($Launcher) {
    $exe = "$taller\Zazalauncher.exe"
    Trae { Invoke-WebRequest -UseBasicParsing "https://github.com/$repo/releases/download/launcher-prueba/Zazalauncher.exe" -OutFile $exe }
    # La versión sale del mismo archivo: así nunca se anuncia una que no es.
    $v = (Get-Item -LiteralPath $exe).VersionInfo.ProductVersion
    if ($v -notmatch '^\d+\.\d+\.\d+$') { throw "El launcher no dice bien su versión: $v" }
    $argumentos += '--launcher', "$v=$exe"
}
if (-not $Lista) {
    $Lista = "$taller\lista-anterior.json"
    Trae { Invoke-WebRequest -UseBasicParsing "$ultima/actualizacion.json" -OutFile $Lista }
    Trae { Invoke-WebRequest -UseBasicParsing "https://github.com/$repo/releases/download/launcher-prueba/zaza-publicar.exe" -OutFile "$Casa\zaza-publicar.exe" }
}
$salida = "$taller\salida"
Push-Location -LiteralPath $Casa
try { & "$Casa\zaza-publicar.exe" cambia $Lista $salida @argumentos } finally { Pop-Location }
if ($LASTEXITCODE -ne 0) { throw 'No se armó el cambio. No se publicó nada.' }

if (-not $Publicar) {
    Write-Host "Solo fue una revisión: no se publicó nada. Quedó en $salida" -ForegroundColor Yellow
    return
}

# El launcher viaja en cada Release, para que el enlace de los amigos no cambie.
if ($Launcher) { Copy-Item -LiteralPath $exe "$salida\Zazalauncher.exe" }
else { Trae { Invoke-WebRequest -UseBasicParsing "$ultima/Zazalauncher.exe" -OutFile "$salida\Zazalauncher.exe" } }
$archivos = (Get-ChildItem -LiteralPath $salida).FullName
# gh la crea como borrador, sube todo y hasta el final la publica.
gh release create "mods-$marca" @archivos --repo $repo --target main --latest --title "Mods $marca" --notes "Lista de mods actualizada. Créditos: https://github.com/$repo/blob/main/docs/creditos.md"
if ($LASTEXITCODE -ne 0) { throw 'GitHub no aceptó la publicación. Revisa si quedó un borrador en Releases.' }

# GitHub puede tardar más de un minuto en mostrar la lista nueva.
$esperada = (Get-FileHash -LiteralPath "$salida\actualizacion.json").Hash
for ($i = 0; $i -lt 60; $i++) {
    Start-Sleep 5
    try {
        Invoke-WebRequest -UseBasicParsing "$ultima/actualizacion.json" -OutFile "$taller\publicada.json"
        if ((Get-FileHash -LiteralPath "$taller\publicada.json").Hash -eq $esperada) {
            Write-Host "PUBLICADO: mods-$marca. A los jugadores les llega al abrir el launcher." -ForegroundColor Green
            return
        }
    } catch { }
}
throw 'Se subió, pero todavía no veo la lista nueva. Revisa la página de Releases antes de repetir.'
