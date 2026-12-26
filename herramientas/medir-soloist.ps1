# Descarga Soloist de Spotify y mide su memoria sin iniciar sesión.
# No guarda ni publica el binario.
$ErrorActionPreference = 'Stop'
$ProgressPreference = 'SilentlyContinue'

function Titulo($t) { Write-Host "`n=== $t ===" }

function Mostrar-Memoria($etiqueta) {
    Titulo $etiqueta
    Get-CimInstance Win32_PerfFormattedData_PerfProc_Process |
        Where-Object { $_.Name -like 'soloist*' } |
        ForEach-Object {
            $p = Get-Process -Id $_.IDProcess
            '{0,-14} pid {1,-6} privada {2,6:N1} MB | total {3,6:N1} MB | reservada {4,6:N1} MB | hilos {5,3} | cpu {6:N2} s' -f `
                $_.Name, $_.IDProcess, ($_.WorkingSetPrivate / 1MB), ($p.WorkingSet64 / 1MB), `
                ($p.PrivateMemorySize64 / 1MB), $p.Threads.Count, $p.TotalProcessorTime.TotalSeconds
        } | Write-Host
}

$raiz = Join-Path $env:RUNNER_TEMP 'medir-soloist'
New-Item -ItemType Directory -Force $raiz | Out-Null
$zip = Join-Path $raiz 'soloist.zip'

Titulo 'Windows'
(Get-CimInstance Win32_OperatingSystem | Select-Object Caption, Version, BuildNumber | Out-String).Trim() | Write-Host

Titulo 'Descarga'
$r = Invoke-WebRequest 'https://soloist-builds.spotifycdn.com/soloist_release_windows_x86_64.zip' -OutFile $zip -PassThru
$r.Headers.GetEnumerator() | Where-Object { $_.Key -in 'Content-Length','Last-Modified','ETag','Content-Type','Cache-Control' } |
    ForEach-Object { "$($_.Key): $($_.Value)" } | Write-Host
"zip: $((Get-Item $zip).Length) bytes, sha256 $((Get-FileHash $zip).Hash)" | Write-Host

Titulo 'Se puede abrir con tar.exe de Windows'
$dir = Join-Path $raiz 'app'
New-Item -ItemType Directory -Force $dir | Out-Null
& "$env:SystemRoot\System32\tar.exe" -xf $zip -C $dir
"codigo de salida $LASTEXITCODE" | Write-Host
Get-ChildItem $dir -Recurse -File | ForEach-Object { '{0,12:N0}  {1}' -f $_.Length, $_.FullName.Substring($dir.Length) } | Write-Host

$exe = (Get-ChildItem $dir -Recurse -Filter 'soloist.exe' | Select-Object -First 1).FullName

Titulo 'Firma'
$f = Get-AuthenticodeSignature $exe
"estado: $($f.Status) - $($f.StatusMessage)" | Write-Host
if ($f.SignerCertificate) {
    "firmante: $($f.SignerCertificate.Subject)" | Write-Host
    "emisor:   $($f.SignerCertificate.Issuer)" | Write-Host
    "huella:   $($f.SignerCertificate.Thumbprint)" | Write-Host
    "vigencia: $($f.SignerCertificate.NotBefore) a $($f.SignerCertificate.NotAfter)" | Write-Host
    "sello:    $($f.TimeStamperCertificate.Subject)" | Write-Host
}
(Get-Item $exe).VersionInfo | Select-Object FileVersion, ProductVersion, CompanyName, ProductName, FileDescription | Format-List | Out-String | Write-Host

Titulo 'Version y ayuda'
& $exe --version 2>&1 | Out-String | Write-Host
"codigo de salida $LASTEXITCODE" | Write-Host
& $exe --help 2>&1 | Out-String | Write-Host

Titulo 'Dispositivos de audio'
Get-CimInstance Win32_SoundDevice | Select-Object Name, Status | Out-String | Write-Host
Get-Service Audiosrv, AudioEndpointBuilder -ErrorAction SilentlyContinue | Select-Object Name, Status, StartType | Out-String | Write-Host
try { Start-Service AudioEndpointBuilder; Start-Service Audiosrv } catch { Write-Host "servicios de audio: $_" }

Titulo 'Guardar una clave falsa por la entrada estandar'
$datos = Join-Path $raiz 'datos'; $cache = Join-Path $raiz 'cache'
New-Item -ItemType Directory -Force $datos, $cache | Out-Null
'clave-falsa-solo-para-medir' | & $exe setup-api-key -D $datos 2>&1 | Out-String | Write-Host
"codigo de salida $LASTEXITCODE" | Write-Host
Get-ChildItem $datos -Recurse -Force | Select-Object FullName, Length | Format-Table -AutoSize | Out-String -Width 200 | Write-Host

Titulo 'Arranque'
$salida = Join-Path $raiz 'salida.txt'; $errores = Join-Path $raiz 'errores.txt'
$argumentos = @('-n','Prueba-CI','--integrator-name','prueba-ci','-D',$datos,'-C',$cache,'-z','0','-w','127.0.0.1:0','-v')
$p = Start-Process $exe -ArgumentList $argumentos -PassThru -NoNewWindow -RedirectStandardOutput $salida -RedirectStandardError $errores

foreach ($s in 3, 10, 30, 60) {
    while (((Get-Date) - $p.StartTime).TotalSeconds -lt $s -and -not $p.HasExited) { Start-Sleep -Milliseconds 250 }
    if ($p.HasExited) { Write-Host "Soloist termino con codigo $($p.ExitCode)"; break }
    Mostrar-Memoria "A los $s segundos"
}

Titulo 'Archivos que crea'
Get-ChildItem $datos, $cache -Recurse -Force | Select-Object FullName, Length | Format-Table -AutoSize | Out-String -Width 200 | Write-Host
foreach ($n in 'ws.addr','ws.port','soloist.pid') {
    $a = Join-Path $datos $n
    if (Test-Path $a) { "$n = $(Get-Content $a -Raw)" | Write-Host }
}

if (-not $p.HasExited) {
    Titulo 'Procesos hijos'
    Get-CimInstance Win32_Process | Where-Object { $_.Name -like 'soloist*' } |
        ForEach-Object { "$($_.ProcessId) (padre $($_.ParentProcessId)): $($_.CommandLine)" } | Write-Host

    Titulo 'Puertos'
    $ids = (Get-Process soloist -ErrorAction SilentlyContinue).Id
    Get-NetTCPConnection -ErrorAction SilentlyContinue | Where-Object { $_.OwningProcess -in $ids } |
        Select-Object LocalAddress, LocalPort, RemoteAddress, RemotePort, State | Format-Table -AutoSize | Out-String | Write-Host
    Get-NetUDPEndpoint -ErrorAction SilentlyContinue | Where-Object { $_.OwningProcess -in $ids } |
        Select-Object LocalAddress, LocalPort | Format-Table -AutoSize | Out-String | Write-Host

    Titulo 'Bibliotecas cargadas'
    (Get-Process -Id $p.Id).Modules | ForEach-Object { '{0,10:N0} KB  {1}' -f ($_.ModuleMemorySize / 1KB), $_.ModuleName } | Write-Host

    Titulo 'WebSocket'
    $puerto = [int]((Get-Content (Join-Path $datos 'ws.port') -Raw).Trim())
    $ws = [System.Net.WebSockets.ClientWebSocket]::new()
    $ws.ConnectAsync([Uri]"ws://127.0.0.1:$puerto/", [Threading.CancellationToken]::None).Wait()
    foreach ($orden in 'get_auth_state','get_state','get_queue') {
        $b = [Text.Encoding]::UTF8.GetBytes("{`"type`":`"command`",`"command`":`"$orden`"}")
        $ws.SendAsync([ArraySegment[byte]]::new($b), 'Text', $true, [Threading.CancellationToken]::None).Wait()
    }
    $buf = [byte[]]::new(65536)
    $fin = (Get-Date).AddSeconds(4)
    while ((Get-Date) -lt $fin) {
        $cts = [Threading.CancellationTokenSource]::new(1500)
        try {
            $res = $ws.ReceiveAsync([ArraySegment[byte]]::new($buf), $cts.Token).GetAwaiter().GetResult()
            Write-Host ('<- ' + [Text.Encoding]::UTF8.GetString($buf, 0, $res.Count))
        } catch { break }
    }

    Mostrar-Memoria 'Con un cliente conectado'

    Titulo 'Recorte del conjunto de trabajo'
    Add-Type -Namespace W -Name K -MemberDefinition @'
[DllImport("kernel32.dll", SetLastError=true)] public static extern bool SetProcessWorkingSetSizeEx(IntPtr h, IntPtr min, IntPtr max, uint flags);
[DllImport("psapi.dll", SetLastError=true)] public static extern bool EmptyWorkingSet(IntPtr h);
'@
    foreach ($q in Get-Process soloist) { "vaciar $($q.Id): $([W.K]::EmptyWorkingSet($q.Handle))" | Write-Host }
    Mostrar-Memoria 'Recien recortado'
    Start-Sleep 20
    Mostrar-Memoria '20 segundos despues de recortar'

    Get-Process soloist -ErrorAction SilentlyContinue | Stop-Process -Force
}

Titulo 'Salida de Soloist'
Get-Content $salida, $errores -ErrorAction SilentlyContinue | Select-Object -First 120 | Write-Host

Remove-Item -Recurse -Force $raiz
