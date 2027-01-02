$ErrorActionPreference = "Stop"
$projectRoot = (Resolve-Path (Join-Path $PSScriptRoot "..")).Path
$runtimeRoot = Join-Path $projectRoot "runtime\image"
$version = "master-1355-0f73299"
$marker = Join-Path $runtimeRoot ".image-runtime-version"

$cpuReady = Test-Path (Join-Path $runtimeRoot "cpu\sd-cli.exe")
$vulkanReady = Test-Path (Join-Path $runtimeRoot "vulkan\sd-cli.exe")
if ((Test-Path $marker) -and ((Get-Content $marker -Raw).Trim() -eq $version) -and $cpuReady -and $vulkanReady) {
    Write-Host "stable-diffusion.cpp runtime $version is already prepared."
    exit 0
}

New-Item -ItemType Directory -Force -Path $runtimeRoot | Out-Null
$workRoot = Join-Path ([System.IO.Path]::GetTempPath()) "LocalMind-image-runtime-$version"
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

function Install-ImageBackend([string]$Archive, [string]$BackendFolder) {
    $extract = Join-Path $workRoot ([IO.Path]::GetFileNameWithoutExtension($Archive))
    New-Item -ItemType Directory -Force -Path $extract | Out-Null
    Expand-Archive -LiteralPath $Archive -DestinationPath $extract -Force
    $cli = Get-ChildItem -LiteralPath $extract -Filter "sd-cli.exe" -File -Recurse | Select-Object -First 1
    if ($null -eq $cli) { throw "sd-cli.exe is missing from $Archive" }
    New-Item -ItemType Directory -Force -Path $BackendFolder | Out-Null
    Get-ChildItem -LiteralPath $cli.Directory.FullName -Force | ForEach-Object {
        Copy-Item -LiteralPath $_.FullName -Destination $BackendFolder -Recurse -Force
    }
    if (-not (Test-Path (Join-Path $BackendFolder "sd-cli.exe"))) {
        throw "Could not install sd-cli.exe into $BackendFolder"
    }
}

$cpuArchive = Download-VerifiedArchive "https://github.com/leejet/stable-diffusion.cpp/releases/download/$version/sd-master-0f73299-bin-win-cpu-x64.zip" "sd-master-0f73299-bin-win-cpu-x64.zip" "c0e49cd989c198fb1a8c7deff1e99cf65bb28f526c3b0ef0d65f9556bea5e9f3"
$vulkanArchive = Download-VerifiedArchive "https://github.com/leejet/stable-diffusion.cpp/releases/download/$version/sd-master-0f73299-bin-win-vulkan-x64.zip" "sd-master-0f73299-bin-win-vulkan-x64.zip" "77c1cbe40f8a5a9d9749e75197d777e7da4f141f5d1df282e78aba646eed8882"

$cpuFolder = Join-Path $runtimeRoot "cpu"
$vulkanFolder = Join-Path $runtimeRoot "vulkan"
Remove-Item $cpuFolder, $vulkanFolder -Recurse -Force -ErrorAction SilentlyContinue
Install-ImageBackend $cpuArchive $cpuFolder
Install-ImageBackend $vulkanArchive $vulkanFolder

Set-Content -LiteralPath $marker -Value $version -Encoding ASCII
Remove-Item $workRoot -Recurse -Force -ErrorAction SilentlyContinue
Write-Host "Image runtime prepared: CPU + Vulkan ($version)."
