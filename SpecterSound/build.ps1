# Compila SpecterSound y deja SpecterSound.exe en esta carpeta.
# Solo necesita Rust (https://rustup.rs) con la cadena x86_64-pc-windows-gnu.
$ErrorActionPreference = 'Stop'
Set-Location $PSScriptRoot
$env:PATH = "$env:USERPROFILE\.cargo\bin;$env:PATH"
$tc = (& rustup toolchain list | Where-Object { $_ -match 'windows-gnu' } | Select-Object -First 1)
if (-not $tc) { throw 'Falta Rust GNU: rustup toolchain install stable-x86_64-pc-windows-gnu' }
$tc = ($tc -split ' ')[0]
$env:RUSTUP_TOOLCHAIN = $tc
$bin = Join-Path (& rustc --print sysroot) 'lib\rustlib\x86_64-pc-windows-gnu\bin'
# Carpeta corta: las rutas largas hacen fallar la compilación en Windows.
$env:CARGO_TARGET_DIR = Join-Path $env:TEMP 'spectersound-build'
$tools = Join-Path $env:CARGO_TARGET_DIR 'tools'
New-Item -ItemType Directory -Force $tools | Out-Null
$env:SPECTER_LLD = Join-Path $bin 'rust-lld.exe'
$env:PATH = "$bin\self-contained;$env:PATH"
& rustc -O -Clink-self-contained=yes tools\lld_shim.rs -o "$tools\dlltool.exe"
if ($LASTEXITCODE) { throw 'No se pudo compilar tools\lld_shim.rs' }
Copy-Item "$tools\dlltool.exe" "$tools\ld.exe" -Force
$env:PATH = "$tools;$env:PATH"
$env:RUSTFLAGS = "-Clink-self-contained=yes -Clink-arg=-B$($tools -replace '\\','/')/"
& cargo build --release
if ($LASTEXITCODE) { throw 'La compilación falló' }
Copy-Item "$env:CARGO_TARGET_DIR\release\SpecterSound.exe" . -Force
Write-Host "Listo: $PSScriptRoot\SpecterSound.exe"
