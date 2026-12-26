# Lo último antes de entregar el ejecutable: que no traiga las puertas de la versión de pruebas y que el
# antivirus de Windows no le encuentre nada.
param([Parameter(Mandatory)][string]$Archivo)

$ErrorActionPreference = 'Stop'
$PSNativeCommandUseErrorActionPreference = $false
$ruta = (Resolve-Path $Archivo).Path

# Los textos de Windows van en UTF-16 y los de Rust en UTF-8, así que se buscan de las dos formas.
$datos = [Text.Encoding]::Latin1.GetString([IO.File]::ReadAllBytes($ruta))
$ancho = { param($t) ($t.ToCharArray() | ForEach-Object { "$_`0" }) -join '' }
if (-not $datos.Contains((& $ancho 'Chincol'))) { throw "$ruta no parece ser Chincol" }
foreach ($texto in 'CHINCOL_SIMULACION', 'CHINCOL_MOTOR', 'CHINCOL_DATOS') {
    if ($datos.Contains($texto) -or $datos.Contains((& $ancho $texto))) { throw "quedó $texto en el ejecutable" }
}
'bien: no trae nada de la versión de pruebas'

# Con las firmas del día. En los equipos de GitHub viene configurado para no mandar muestras a nadie, y con
# -DisableRemediation revisa el archivo aunque el disco entero esté excluido.
$defender = Get-ChildItem "$env:ProgramData\Microsoft\Windows Defender\Platform\*\MpCmdRun.exe" -ErrorAction Ignore |
    Sort-Object LastWriteTime | Select-Object -Last 1 -ExpandProperty FullName
if (-not $defender) { $defender = "$env:ProgramFiles\Windows Defender\MpCmdRun.exe" }
& $defender -SignatureUpdate | Select-Object -Last 2
$estado = Get-MpComputerStatus
"firmas $($estado.AntivirusSignatureVersion) del $($estado.AntivirusSignatureLastUpdated)"
$dice = & $defender -Scan -ScanType 3 -File $ruta -DisableRemediation | Out-String
$codigo = $LASTEXITCODE
$dice.Trim()
if ($codigo -ne 0 -or $dice -notmatch 'found no threats') { throw "el antivirus terminó con $codigo" }
'bien: el antivirus de Windows no encontró nada'
exit 0
