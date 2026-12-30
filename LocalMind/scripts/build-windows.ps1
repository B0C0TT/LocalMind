$ErrorActionPreference = "Stop"
$projectRoot = (Resolve-Path (Join-Path $PSScriptRoot "..")).Path
Push-Location $projectRoot
try {
    & (Join-Path $PSScriptRoot "prepare-runtime.ps1")
    if (-not (Test-Path "runtime\cpu\llama-server.exe")) { throw "CPU runtime is missing" }
    if (-not (Test-Path "runtime\cuda\llama-server.exe")) { throw "CUDA runtime is missing" }

    cargo build --release --target x86_64-pc-windows-msvc
    if ($LASTEXITCODE -ne 0) { throw "Cargo build failed" }

    $dist = Join-Path $projectRoot "dist\LocalMind"
    New-Item -ItemType Directory -Force -Path $dist | Out-Null
    Copy-Item (Join-Path $projectRoot "target\x86_64-pc-windows-msvc\release\localmind.exe") $dist -Force
    Copy-Item (Join-Path $projectRoot "catalog") $dist -Recurse -Force
    Copy-Item (Join-Path $projectRoot "runtime") $dist -Recurse -Force
    Copy-Item (Join-Path $projectRoot "README.md") $dist -Force

    Write-Host "Output: $dist"
} finally {
    Pop-Location
}
