$ErrorActionPreference = "Stop"
$projectRoot = (Resolve-Path (Join-Path $PSScriptRoot "..")).Path
Push-Location $projectRoot
try {
    cargo build --release --target x86_64-pc-windows-msvc
    if ($LASTEXITCODE -ne 0) { throw "Cargo build failed" }

    $dist = Join-Path $projectRoot "dist\\LocalMind"
    New-Item -ItemType Directory -Force -Path $dist | Out-Null
    Copy-Item (Join-Path $projectRoot "target\\x86_64-pc-windows-msvc\\release\\localmind.exe") $dist -Force
    Copy-Item (Join-Path $projectRoot "catalog") $dist -Recurse -Force

    $runtimeSource = Join-Path $projectRoot "runtime"
    $runtimeDest = Join-Path $dist "runtime"
    New-Item -ItemType Directory -Force -Path $runtimeDest | Out-Null
    if (Test-Path (Join-Path $runtimeSource "llama-server.exe")) {
        Copy-Item (Join-Path $runtimeSource "*") $runtimeDest -Recurse -Force
    } else {
        Write-Warning "runtime\\llama-server.exe is missing. The UI can start, but local inference will not work."
    }
    Write-Host "Output: $dist"
} finally {
    Pop-Location
}
