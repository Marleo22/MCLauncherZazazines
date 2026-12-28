# Comprueba si Mojang ya acepta Zazalauncher. Entra con la cuenta por la pagina
# de Microsoft y no guarda ni muestra nada de ella.
& {
    $ErrorActionPreference = 'Stop'; $ProgressPreference = 'SilentlyContinue'
    [Net.ServicePointManager]::SecurityProtocol = [Net.ServicePointManager]::SecurityProtocol -bor [Net.SecurityProtocolType]::Tls12
    $app = '4724749e-acc0-4b5a-8253-5d9c580a08ba'
    $ms = 'https://login.microsoftonline.com/consumers/oauth2/v2.0'

    # Devuelve la respuesta, o el error que mando el servidor.
    function Pide($url, $cuerpo, [switch]$Json) {
        $p = @{ Uri = $url; Method = 'Post'; Body = $cuerpo; UseBasicParsing = $true }
        if ($Json) { $p.Body = $cuerpo | ConvertTo-Json -Depth 5; $p.ContentType = 'application/json'; $p.Headers = @{ Accept = 'application/json' } }
        try { @{ bien = Invoke-RestMethod @p } }
        catch {
            $codigo = 0; if ($_.Exception.Response) { $codigo = [int]$_.Exception.Response.StatusCode }
            $texto = "$($_.ErrorDetails.Message)"; if (-not $texto) { $texto = $_.Exception.Message }
            @{ codigo = $codigo; texto = $texto }
        }
    }
    function Fin($que, $color) { Write-Host "`nRESULTADO: $que`n" -ForegroundColor $color }

    $r = Pide "$ms/devicecode" @{ client_id = $app; scope = 'XboxLive.signin' }
    if (-not $r.bien) { Fin "Microsoft no reconoce la app. $($r.texto)" Red; return }
    $c = $r.bien
    Write-Host "`nSe va a abrir una pagina de Microsoft. Escribe este codigo y entra con tu cuenta de Minecraft:`n"
    Write-Host "    $($c.user_code)`n" -ForegroundColor Cyan
    if (-not $env:ZAZA_REVISA) { Start-Process $c.verification_uri }

    $espera = [int]$c.interval; $hasta = (Get-Date).AddSeconds([int]$c.expires_in)
    while ($true) {
        Start-Sleep $espera
        $r = Pide "$ms/token" @{ client_id = $app; device_code = $c.device_code; grant_type = 'urn:ietf:params:oauth:grant-type:device_code' }
        if ($r.bien) { break }
        if ($r.texto -match 'slow_down') { $espera += 5 }
        elseif ($r.texto -notmatch 'authorization_pending') { Fin "No se pudo entrar. $($r.texto)" Red; return }
        if ($env:ZAZA_REVISA) { "espera bien: $($r.codigo)"; return }
        if ((Get-Date) -gt $hasta) { Fin 'Se acabo el tiempo. Corre la prueba otra vez.' Yellow; return }
    }
    Write-Host 'Entraste. Preguntando a Xbox y a Minecraft...'

    $r = Pide 'https://user.auth.xboxlive.com/user/authenticate' -Json @{
        Properties = @{ AuthMethod = 'RPS'; SiteName = 'user.auth.xboxlive.com'; RpsTicket = "d=$($r.bien.access_token)" }
        RelyingParty = 'http://auth.xboxlive.com'; TokenType = 'JWT'
    }
    if (-not $r.bien) { Fin "Xbox no acepto la cuenta ($($r.codigo)). $($r.texto)" Red; return }
    $r = Pide 'https://xsts.auth.xboxlive.com/xsts/authorize' -Json @{
        Properties = @{ SandboxId = 'RETAIL'; UserTokens = @($r.bien.Token) }
        RelyingParty = 'rp://api.minecraftservices.com/'; TokenType = 'JWT'
    }
    if (-not $r.bien) { Fin "Xbox no dio permiso a la cuenta ($($r.codigo)). $($r.texto)" Red; return }
    $x = $r.bien
    $r = Pide 'https://api.minecraftservices.com/authentication/login_with_xbox' -Json @{
        identityToken = "XBL3.0 x=$($x.DisplayClaims.xui[0].uhs);$($x.Token)"
    }
    if ($r.bien) { Fin 'APROBADA. Mojang ya acepta Zazalauncher.' Green }
    elseif ($r.codigo -eq 403 -or $r.texto -match 'app registration') { Fin 'TODAVIA NO. Mojang no tiene la app en su lista.' Yellow }
    else { Fin "Minecraft contesto otra cosa ($($r.codigo)). $($r.texto)" Red }
}
