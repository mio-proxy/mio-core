param(
  [ValidateSet('arm64-v8a','x86_64')][string]$Abi = 'arm64-v8a',
  [string]$OutDir = ''
)

$ErrorActionPreference = 'Stop'

$scriptDir = Split-Path -Parent $MyInvocation.MyCommand.Path
if ([string]::IsNullOrWhiteSpace($OutDir)) {
  $OutDir = Join-Path $scriptDir "dist\$Abi"
}
New-Item -ItemType Directory -Force -Path $OutDir | Out-Null

$ndkHome = if ($env:ANDROID_NDK_HOME) { $env:ANDROID_NDK_HOME } else { 'D:\software\psoft\android-sdk\ndk\27.2.12479018' }
$llvmBin = "$ndkHome\toolchains\llvm\prebuilt\windows-x86_64\bin"

if ($Abi -eq 'arm64-v8a') {
  $env:GOARCH = 'arm64'
  $env:CC = "$llvmBin\aarch64-linux-android26-clang.cmd"
} else {
  $env:GOARCH = 'amd64'
  $env:CC = "$llvmBin\x86_64-linux-android26-clang.cmd"
}

$env:GOOS = 'android'
$env:CGO_ENABLED = '1'
if (-not (Test-Path $env:CC)) { throw "NDK clang not found: $env:CC" }

$tags = 'with_gvisor,with_quic,with_dhcp,with_wireguard,with_utls,with_clash_api,badlinkname,tfogo_checklinkname0'
$outSo = Join-Path $OutDir 'libmio_singbox.so'

Push-Location $scriptDir
try {
  Write-Host "==> Building libmio_singbox.so ($Abi)..."
  & go build -v -mod=mod -buildmode=c-shared -trimpath -tags $tags -ldflags="-checklinkname=0 -s -w -buildid= -X github.com/sagernet/sing-box/constant.Version=1.14.11 -extldflags '-Wl,-soname,libmio_singbox.so'" -o $outSo .
  if ($LASTEXITCODE -ne 0) { throw "go build failed (exit $LASTEXITCODE)" }
} finally {
  Pop-Location
}

$nm = "$llvmBin\llvm-nm.exe"
if (Test-Path $nm) {
  Write-Host "==> Exported C symbols:"
  & $nm -D --defined-only $outSo | Select-String 'mio_singbox_'
}

$sizeMb = [Math]::Round((Get-Item $outSo).Length / 1MB, 2)
Write-Host "OK: $outSo ($sizeMb MB)"
