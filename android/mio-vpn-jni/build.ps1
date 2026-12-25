param(
  [string[]]$Abis = @('x86_64','arm64-v8a')
)

$ErrorActionPreference = 'Stop'

$scriptDir = Split-Path -Parent $MyInvocation.MyCommand.Path
$ndkHome = if ($env:ANDROID_NDK_HOME) { $env:ANDROID_NDK_HOME } else { 'D:\software\psoft\android-sdk\ndk\27.2.12479018' }
$llvmBin = Join-Path $ndkHome 'toolchains\llvm\prebuilt\windows-x86_64\bin'
$nm = Join-Path $llvmBin 'llvm-nm.exe'

if (-not (Test-Path $nm)) { throw "llvm-nm not found: $nm" }

$env:ANDROID_NDK_HOME = $ndkHome
$env:CC_x86_64_linux_android = Join-Path $llvmBin 'x86_64-linux-android26-clang.cmd'
$env:AR_x86_64_linux_android = Join-Path $llvmBin 'llvm-ar.exe'
$env:CARGO_TARGET_X86_64_LINUX_ANDROID_LINKER = $env:CC_x86_64_linux_android
$env:CC_aarch64_linux_android = Join-Path $llvmBin 'aarch64-linux-android26-clang.cmd'
$env:AR_aarch64_linux_android = Join-Path $llvmBin 'llvm-ar.exe'
$env:CARGO_TARGET_AARCH64_LINUX_ANDROID_LINKER = $env:CC_aarch64_linux_android

$targetRoot = Join-Path $scriptDir 'target'
$env:CARGO_TARGET_DIR = $targetRoot

Push-Location $scriptDir
try {
  foreach ($abi in $Abis) {
    $triple = switch ($abi) {
      'x86_64'    { 'x86_64-linux-android' }
      'arm64-v8a' { 'aarch64-linux-android' }
      default     { throw "Unsupported ABI: $abi" }
    }
    Write-Host "==> Building libmio_vpn.so for $abi ($triple)"
    & cargo build --release --target $triple
    if ($LASTEXITCODE -ne 0) { throw "cargo build failed for $triple (exit $LASTEXITCODE)" }

    $src = Join-Path $targetRoot "$triple\release\libmio_vpn.so"
    if (-not (Test-Path $src)) { throw "Missing output: $src" }

    $distDir = Join-Path $scriptDir "dist\$abi"
    New-Item -ItemType Directory -Force -Path $distDir | Out-Null
    $dst = Join-Path $distDir 'libmio_vpn.so'
    Copy-Item -Force $src $dst

    $syms = & $nm -D --defined-only $dst | Select-String 'Java_com_mioproxy_android_MioVpnCore_'
    $syms | ForEach-Object { Write-Host "  $_" }
    if ($syms.Count -ne 5) {
      throw "Expected 5 MioVpnCore JNI exports in $dst, got $($syms.Count)"
    }
    $sizeKb = [Math]::Round((Get-Item $dst).Length / 1KB, 1)
    Write-Host "OK: $dst ($sizeKb KB)"
  }
} finally {
  Pop-Location
}
