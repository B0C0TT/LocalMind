$ErrorActionPreference = "Stop"

$projectRoot = (Resolve-Path (Join-Path $PSScriptRoot "..")).Path
$runtimeRoot = Join-Path $projectRoot "runtime"
$version = "b13802"
$marker = Join-Path $runtimeRoot ".runtime-version"

$cpuServer = Join-Path $runtimeRoot "cpu\llama-server.exe"
$cudaServer = Join-Path $runtimeRoot "cuda\llama-server.exe"
$cudaDlls = @("ggml-cuda.dll", "cudart64_12.dll", "cublas64_12.dll", "cublasLt64_12.dll")
$cudaReady = (Test-Path $cudaServer) -and (@($cudaDlls | Where-Object { -not (Test-Path (Join-Path (Join-Path $runtimeRoot "cuda") $_)) }).Count -eq 0)

if ((Test-Path $marker) -and ((Get-Content $marker -Raw).Trim() -eq $version) -and (Test-Path $cpuServer) -and $cudaReady) {
    Write-Host "llama.cpp runtime $version is already prepared."
    exit 0
}

New-Item -ItemType Directory -Force -Path $runtimeRoot | Out-Null
$workRoot = Join-Path ([System.IO.Path]::GetTempPath()) "LocalMind-runtime-$version"
Remove-Item $workRoot -Recurse -Force -ErrorAction SilentlyContinue
New-Item -ItemType Directory -Force -Path $workRoot | Out-Null

function Download-VerifiedArchive([string]$Url, [string]$FileName, [string]$ExpectedSha256) {
    $destination = Join-Path $workRoot $FileName
    Write-Host "Downloading $FileName ..."
    & curl.exe --location --fail --retry 5 --retry-delay 2 --output $destination $Url
    if ($LASTEXITCODE -ne 0) { throw "Download failed: $FileName" }

    $actual = (Get-FileHash -LiteralPath $destination -Algorithm SHA256).Hash.ToLowerInvariant()
    if ($actual -ne $ExpectedSha256.ToLowerInvariant()) {
        throw "SHA-256 mismatch for $FileName. Expected $ExpectedSha256, got $actual"
    }
    return $destination
}

function Expand-IntoFolder([string]$Archive, [string]$Folder) {
    New-Item -ItemType Directory -Force -Path $Folder | Out-Null
    $extract = Join-Path $workRoot ([IO.Path]::GetFileNameWithoutExtension($Archive))
    New-Item -ItemType Directory -Force -Path $extract | Out-Null
    Expand-Archive -LiteralPath $Archive -DestinationPath $extract -Force
    Get-ChildItem -LiteralPath $extract -Force | Copy-Item -Destination $Folder -Recurse -Force
}

function Move-RequiredFileToRoot([string]$Folder, [string]$FileName) {
    $found = Get-ChildItem -LiteralPath $Folder -Filter $FileName -File -Recurse | Select-Object -First 1
    if ($null -eq $found) { throw "Required runtime file is missing: $FileName" }
    $target = Join-Path $Folder $FileName
    if ($found.FullName -ne $target) {
        Copy-Item -LiteralPath $found.FullName -Destination $target -Force
    }
}

# These three assets are pinned to the same llama.cpp release. Their SHA-256
# values are published in the release attestation and checked before extraction.
$cpuArchive = Download-VerifiedArchive "https://github.com/ggml-org/llama.cpp/releases/download/$version/llama-$version-bin-win-cpu-x64.zip" "llama-$version-bin-win-cpu-x64.zip" "55e3a2d2c357e6b5d44a55c1490e60f8792fc4b31145e370f10ee487d3410a41"
$cudaArchive = Download-VerifiedArchive "https://github.com/ggml-org/llama.cpp/releases/download/$version/llama-$version-bin-win-cuda-12.4-x64.zip" "llama-$version-bin-win-cuda-12.4-x64.zip" "8972758d9b49df5b62c5a5b9be62ae65b1132608c8da71d2d1ded0125485721f"
$cudartArchive = Download-VerifiedArchive "https://github.com/ggml-org/llama.cpp/releases/download/$version/cudart-llama-bin-win-cuda-12.4-x64.zip" "cudart-llama-bin-win-cuda-12.4-x64.zip" "8c79a9b226de4b3cacfd1f83d24f962d0773be79f1e7b75c6af4ded7e32ae1d6"

$cpuFolder = Join-Path $runtimeRoot "cpu"
$cudaFolder = Join-Path $runtimeRoot "cuda"
Remove-Item $cpuFolder, $cudaFolder -Recurse -Force -ErrorAction SilentlyContinue

Expand-IntoFolder $cpuArchive $cpuFolder
Expand-IntoFolder $cudaArchive $cudaFolder
Expand-IntoFolder $cudartArchive $cudaFolder

Move-RequiredFileToRoot $cpuFolder "llama-server.exe"
Move-RequiredFileToRoot $cudaFolder "llama-server.exe"
foreach ($dll in $cudaDlls) {
    Move-RequiredFileToRoot $cudaFolder $dll
}

Set-Content -LiteralPath $marker -Value $version -Encoding ASCII
Remove-Item $workRoot -Recurse -Force -ErrorAction SilentlyContinue
Write-Host "Runtime prepared: CPU + NVIDIA CUDA 12.4 ($version)."
