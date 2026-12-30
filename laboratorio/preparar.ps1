# Cuenta en qué equipo está, compila el laboratorio y deja `lab.exe` y `programa.bin` en la carpeta del repositorio.
$ErrorActionPreference = 'Stop'
$ProgressPreference = 'SilentlyContinue'
$s = Get-CimInstance Win32_OperatingSystem
"## $($s.Caption) $($s.BuildNumber), $([math]::Round($s.TotalVisibleMemorySize / 1MB, 1)) GB, $env:NUMBER_OF_PROCESSORS hilos, $env:PROCESSOR_ARCHITECTURE"
try { Get-MMAgent | Format-List ApplicationPreLaunch, MemoryCompression, PageCombining, OperationAPI | Out-String } catch { "sin Get-MMAgent: $_" }
Get-CimInstance Win32_PageFileUsage | Format-List Name, AllocatedBaseSize, CurrentUsage, PeakUsage | Out-String
if (-not (Get-Command cargo -ErrorAction SilentlyContinue)) {
    $de = if ($env:PROCESSOR_ARCHITECTURE -eq 'ARM64') { 'aarch64' } else { 'x86_64' }
    Invoke-WebRequest "https://win.rustup.rs/$de" -OutFile rustup-init.exe
    ./rustup-init.exe -y --quiet --profile minimal --default-toolchain stable
    $env:PATH += ";$env:USERPROFILE\.cargo\bin"
}
rustc --version --verbose
cargo build --release --locked --manifest-path laboratorio/Cargo.toml --target-dir lab-target
if ($LASTEXITCODE) { exit $LASTEXITCODE }
Copy-Item lab-target/release/lab.exe lab.exe
# Un programa de verdad, del tamaño del motor de Spotify.
$dll = Get-ChildItem "$(rustc --print sysroot)\bin\rustc_driver-*.dll" | Select-Object -First 1
$b = [byte[]]::new(23MB)
$f = [IO.File]::OpenRead($dll.FullName)
[void]$f.Seek(40MB, 'Begin')
$f.ReadExactly($b, 0, $b.Length)
$f.Close()
[IO.File]::WriteAllBytes("$pwd\programa.bin", $b)
