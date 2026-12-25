param(
  [ValidateSet('arm64-v8a','x86_64')][string]$Abi = 'x86_64',
  [string]$OutDir = ''
)

$ErrorActionPreference = 'Stop'

$scriptDir = Split-Path -Parent $MyInvocation.MyCommand.Path
$srcDir = Join-Path $scriptDir '.src'
if (-not (Test-Path (Join-Path $srcDir 'bins\android\Cargo.toml'))) {
  throw "Concord source not found at $srcDir. Clone https://github.com/concord-net/concord.git into $srcDir first."
}
if ([string]::IsNullOrWhiteSpace($OutDir)) {
  $OutDir = Join-Path $scriptDir "dist\$Abi"
}
New-Item -ItemType Directory -Force -Path $OutDir | Out-Null

$androidHome = if ($env:ANDROID_HOME) { $env:ANDROID_HOME } else { 'D:\software\psoft\android-sdk' }
$ndkHome = if ($env:ANDROID_NDK_HOME) { $env:ANDROID_NDK_HOME } else { "$androidHome\ndk\27.2.12479018" }
$llvmBin = "$ndkHome\toolchains\llvm\prebuilt\windows-x86_64\bin"
$ndkFwd = $ndkHome -replace '\\','/'
$ninjaDir = "$androidHome\cmake\3.22.1\bin"
if (Test-Path $ninjaDir) {
  $env:PATH = "$ninjaDir;$env:PATH"
}
$env:LIBCLANG_PATH = if ($env:LIBCLANG_PATH) { $env:LIBCLANG_PATH } else { 'C:\Users\zhuzi\scoop\apps\llvm\current\bin' }
$env:ANDROID_NDK_HOME = $ndkHome
$env:ANDROID_NDK = $ndkFwd
$env:ANDROID_ABI = $Abi
$env:ANDROID_PLATFORM = 'android-26'
$env:CMAKE_GENERATOR = 'Ninja'
$toolchainFile = (Join-Path $scriptDir "android-$Abi.cmake") -replace '\\','/'
$env:CMAKE_TOOLCHAIN_FILE = $toolchainFile
$env:BORING_BSSL_RUST_CPPLIB = 'c++_static'
$env:RUSTFLAGS = '-C link-arg=-lc++abi'

if ($Abi -eq 'arm64-v8a') {
  $rustTarget = 'aarch64-linux-android'
  $clang = "$llvmBin\aarch64-linux-android26-clang.cmd"
  $clangxx = "$llvmBin\aarch64-linux-android26-clang++.cmd"
  $env:CMAKE_TOOLCHAIN_FILE_aarch64_linux_android = $toolchainFile
  $env:CC_aarch64_linux_android = $clang
  $env:CXX_aarch64_linux_android = $clangxx
  $env:AR_aarch64_linux_android = "$llvmBin\llvm-ar.exe"
  $env:CARGO_TARGET_AARCH64_LINUX_ANDROID_LINKER = $clang
  $env:CFLAGS_aarch64_linux_android = '-DNDEBUG'
  $env:CXXFLAGS_aarch64_linux_android = '-DNDEBUG'
  $env:BINDGEN_EXTRA_CLANG_ARGS_aarch64_linux_android = "--sysroot=$ndkFwd/toolchains/llvm/prebuilt/windows-x86_64/sysroot -D__ANDROID_API__=26"
} else {
  $rustTarget = 'x86_64-linux-android'
  $clang = "$llvmBin\x86_64-linux-android26-clang.cmd"
  $clangxx = "$llvmBin\x86_64-linux-android26-clang++.cmd"
  $env:CMAKE_TOOLCHAIN_FILE_x86_64_linux_android = $toolchainFile
  $env:CC_x86_64_linux_android = $clang
  $env:CXX_x86_64_linux_android = $clangxx
  $env:AR_x86_64_linux_android = "$llvmBin\llvm-ar.exe"
  $env:CARGO_TARGET_X86_64_LINUX_ANDROID_LINKER = $clang
  $env:CFLAGS_x86_64_linux_android = '-DNDEBUG'
  $env:CXXFLAGS_x86_64_linux_android = '-DNDEBUG'
  $env:BINDGEN_EXTRA_CLANG_ARGS_x86_64_linux_android = "--sysroot=$ndkFwd/toolchains/llvm/prebuilt/windows-x86_64/sysroot -D__ANDROID_API__=26"
}

if (-not (Test-Path $clang)) { throw "NDK clang not found: $clang" }

Push-Location $srcDir
try {
  Write-Host "==> Building concord-android ($Abi / $rustTarget)..."
  & cargo build --release -p concord-android --target $rustTarget
  if ($LASTEXITCODE -ne 0) { throw "cargo build failed (exit $LASTEXITCODE)" }
} finally {
  Pop-Location
}

$candidates = @()
if ($env:CARGO_TARGET_DIR) {
  $candidates += (Join-Path $env:CARGO_TARGET_DIR "$rustTarget\release\libconcord.so")
}
$candidates += (Join-Path $srcDir "target\$rustTarget\release\libconcord.so")
$builtSo = $candidates | Where-Object { Test-Path $_ } | Select-Object -First 1
if (-not $builtSo) { throw "Built libconcord.so not found in: $($candidates -join ', ')" }

$outSo = Join-Path $OutDir 'libconcord.so'
Copy-Item -Force $builtSo $outSo

$nm = "$llvmBin\llvm-nm.exe"
if (Test-Path $nm) {
  Write-Host "==> Exported C symbols:"
  & $nm -D --defined-only $outSo | Select-String 'concord_'
}

$re = "$llvmBin\llvm-readelf.exe"
if (Test-Path $re) {
  Write-Host "==> ELF dynamic tags:"
  & $re -d $outSo | Select-String 'SONAME|NEEDED'
}

$sizeMb = [Math]::Round((Get-Item $outSo).Length / 1MB, 2)
Write-Host "OK: $outSo ($sizeMb MB)"
