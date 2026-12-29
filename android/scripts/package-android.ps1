param(
  [Parameter(Mandatory=$true)][ValidateSet('miobox','miocat')][string]$App,
  [string]$Abi = 'arm64-v8a',
  [switch]$SkipRust,
  [string[]]$ExtraLibPaths = @(),
  [string]$OutDir = ''
)

$ErrorActionPreference = 'Stop'

$scriptDir = Split-Path -Parent $MyInvocation.MyCommand.Path
$androidDir = Split-Path -Parent $scriptDir
$mioCoreDir = Split-Path -Parent $androidDir
$workspaceRoot = Split-Path -Parent $mioCoreDir
$appDir = Join-Path $workspaceRoot $App

if (-not (Test-Path $appDir)) {
  throw "App directory not found: $appDir"
}

if ([string]::IsNullOrWhiteSpace($OutDir)) {
  $OutDir = Join-Path $appDir 'dist\android'
}

$androidHome = if ($env:ANDROID_HOME) { $env:ANDROID_HOME } else { 'D:\software\psoft\android-sdk' }
$javaHome = if ($env:JAVA_HOME) { $env:JAVA_HOME } else { 'C:\Users\zhuzi\scoop\apps\openjdk17\current' }
$ndkHome = if ($env:ANDROID_NDK_HOME) { $env:ANDROID_NDK_HOME } else { 'D:\software\psoft\android-sdk\ndk\27.2.12479018' }
$libclangPath = if ($env:LIBCLANG_PATH) { $env:LIBCLANG_PATH } else { 'C:\Users\zhuzi\scoop\apps\llvm\current\bin' }

if (-not (Test-Path $androidHome)) { throw "ANDROID_HOME not found: $androidHome" }
if (-not (Test-Path $javaHome)) { throw "JAVA_HOME not found: $javaHome" }

$btDir = Get-ChildItem (Join-Path $androidHome 'build-tools') -Directory | Sort-Object Name -Descending | Select-Object -First 1
if (-not $btDir) { throw "No Android build-tools found under $androidHome\build-tools" }
$bt = $btDir.FullName

$platDir = Get-ChildItem (Join-Path $androidHome 'platforms') -Directory -Filter 'android-*' |
  Sort-Object { [int]($_.Name -replace '^android-','') } -Descending |
  Select-Object -First 1
if (-not $platDir) { throw "No Android platform found under $androidHome\platforms" }
$androidJar = Join-Path $platDir.FullName 'android.jar'
$targetSdk = [int]($platDir.Name -replace '^android-','')
$minSdk = 26

$aapt2 = Join-Path $bt 'aapt2.exe'
$zipalign = Join-Path $bt 'zipalign.exe'
$apksigner = Join-Path $bt 'apksigner.bat'
$d8Jar = Join-Path $bt 'lib\d8.jar'
$javac = Join-Path $javaHome 'bin\javac.exe'
$javaBin = Join-Path $javaHome 'bin\java.exe'
$keytool = Join-Path $javaHome 'bin\keytool.exe'

foreach ($tool in @($aapt2, $zipalign, $apksigner, $d8Jar, $javac, $javaBin, $keytool, $androidJar)) {
  if (-not (Test-Path $tool)) { throw "Required tool missing: $tool" }
}

$nshJson = Get-Content (Join-Path $appDir 'nsh.json') -Raw | ConvertFrom-Json
$appName = [string]$nshJson.name
$packageId = [string]$nshJson.id
$appVersion = [string]$nshJson.version
$buildCode = [int]$nshJson.build
if ($buildCode -le 0) { $buildCode = 1 }

$work = Join-Path $appDir ".nsh\android-repack\$Abi"
if (Test-Path $work) { Remove-Item -Recurse -Force $work }
New-Item -ItemType Directory -Force -Path $work, $OutDir | Out-Null

$nshExtract = Join-Path $work 'nsh-x'
New-Item -ItemType Directory -Force -Path $nshExtract | Out-Null

$baseNshApk = Join-Path $appDir ".nsh\out\$appName.apk"

if ($SkipRust) {
  if (-not (Test-Path $baseNshApk)) {
    throw "Base NSH APK not found at $baseNshApk. Run without -SkipRust first."
  }
  Write-Host "==> Refreshing JS bundle via nsh build --release ($App)"
  Push-Location $appDir
  try {
    & nsh build --release
    if ($LASTEXITCODE -ne 0) { throw "nsh build --release failed (exit $LASTEXITCODE)" }
  } finally {
    Pop-Location
  }
  Write-Host "==> Extracting base NSH APK: $baseNshApk"
} else {
  Write-Host "==> Building native Rust & NSH APK via nsh package --target android --abi $Abi ($App)"
  $env:ANDROID_HOME = $androidHome
  $env:ANDROID_NDK_HOME = $ndkHome
  $env:JAVA_HOME = $javaHome
  $env:LIBCLANG_PATH = $libclangPath
  $ndkForward = $ndkHome -replace '\\','/'
  $env:PATH = "$javaHome\bin;$androidHome\platform-tools;$env:PATH"
  if ($Abi -eq 'arm64-v8a') {
    $env:BINDGEN_EXTRA_CLANG_ARGS_aarch64_linux_android = "--target=aarch64-linux-android26 --sysroot=$ndkForward/toolchains/llvm/prebuilt/windows-x86_64/sysroot -D__ANDROID_API__=26"
    $env:CC_aarch64_linux_android = "$ndkHome\toolchains\llvm\prebuilt\windows-x86_64\bin\aarch64-linux-android26-clang.cmd"
    $env:AR_aarch64_linux_android = "$ndkHome\toolchains\llvm\prebuilt\windows-x86_64\bin\llvm-ar.exe"
    $env:CARGO_TARGET_AARCH64_LINUX_ANDROID_LINKER = $env:CC_aarch64_linux_android
  } elseif ($Abi -eq 'armeabi-v7a') {
    $env:BINDGEN_EXTRA_CLANG_ARGS_armv7_linux_androideabi = "--target=armv7a-linux-androideabi26 --sysroot=$ndkForward/toolchains/llvm/prebuilt/windows-x86_64/sysroot -D__ANDROID_API__=26"
    $env:CC_armv7_linux_androideabi = "$ndkHome\toolchains\llvm\prebuilt\windows-x86_64\bin\armv7a-linux-androideabi26-clang.cmd"
    $env:AR_armv7_linux_androideabi = "$ndkHome\toolchains\llvm\prebuilt\windows-x86_64\bin\llvm-ar.exe"
    $env:CARGO_TARGET_ARMV7_LINUX_ANDROIDEABI_LINKER = $env:CC_armv7_linux_androideabi
  } elseif ($Abi -eq 'x86_64') {
    $env:BINDGEN_EXTRA_CLANG_ARGS_x86_64_linux_android = "--target=x86_64-linux-android26 --sysroot=$ndkForward/toolchains/llvm/prebuilt/windows-x86_64/sysroot -D__ANDROID_API__=26"
    $env:CC_x86_64_linux_android = "$ndkHome\toolchains\llvm\prebuilt\windows-x86_64\bin\x86_64-linux-android26-clang.cmd"
    $env:AR_x86_64_linux_android = "$ndkHome\toolchains\llvm\prebuilt\windows-x86_64\bin\llvm-ar.exe"
    $env:CARGO_TARGET_X86_64_LINUX_ANDROID_LINKER = $env:CC_x86_64_linux_android
  }
  Push-Location $appDir
  try {
    & nsh package --target android --abi $Abi
    if ($LASTEXITCODE -ne 0) { throw "nsh package failed (exit $LASTEXITCODE)" }
  } finally {
    Pop-Location
  }
}

Add-Type -AssemblyName System.IO.Compression
Add-Type -AssemblyName System.IO.Compression.FileSystem
[System.IO.Compression.ZipFile]::ExtractToDirectory($baseNshApk, $nshExtract)

if ($SkipRust) {
  $freshBundle = Join-Path $appDir '.nsh\out\bundle.nshc'
  if (-not (Test-Path $freshBundle)) {
    throw "Fresh bundle.nshc not found at $freshBundle"
  }
  $destBundle = Join-Path $nshExtract 'assets\nsh\bundle.nshc'
  New-Item -ItemType Directory -Force -Path (Split-Path -Parent $destBundle) | Out-Null
  Copy-Item -Force $freshBundle $destBundle
}

$nshSo = Join-Path $nshExtract "lib\$Abi\libnsh.so"
if (-not (Test-Path $nshSo)) {
  throw "Missing libnsh.so for ABI '$Abi' in $baseNshApk"
}

Write-Host "==> Compiling Android resources & manifest"
$resSrc = Join-Path $work 'res-src'
New-Item -ItemType Directory -Force -Path $resSrc | Out-Null
Copy-Item -Recurse -Force (Join-Path $androidDir 'res\*') $resSrc
$iconDstDir = Join-Path $resSrc 'mipmap-xxxhdpi'
New-Item -ItemType Directory -Force -Path $iconDstDir | Out-Null
Copy-Item -Force (Join-Path $appDir 'assets\icon.png') (Join-Path $iconDstDir 'ic_launcher.png')

$schemesFilter = ''
if ($nshJson.schemes -and $nshJson.schemes.Count -gt 0) {
  $dataTags = ($nshJson.schemes | ForEach-Object { "                <data android:scheme=`"$_`" />" }) -join "`n"
  $schemesFilter = @"
            <intent-filter>
                <action android:name="android.intent.action.VIEW" />
                <category android:name="android.intent.category.DEFAULT" />
                <category android:name="android.intent.category.BROWSABLE" />
$dataTags
            </intent-filter>
"@
}

$manifestTpl = Get-Content (Join-Path $androidDir 'AndroidManifest.template.xml') -Raw
$manifestXml = $manifestTpl.
  Replace('{{PACKAGE_ID}}', $packageId).
  Replace('{{APP_NAME}}', $appName).
  Replace('{{SCHEMES_FILTER}}', $schemesFilter)
$manifestPath = Join-Path $work 'AndroidManifest.xml'
[System.IO.File]::WriteAllText($manifestPath, $manifestXml, (New-Object System.Text.UTF8Encoding($false)))

$resZip = Join-Path $work 'res.zip'
& $aapt2 compile --dir $resSrc -o $resZip
if ($LASTEXITCODE -ne 0) { throw "aapt2 compile failed (exit $LASTEXITCODE)" }

$baseApk = Join-Path $work 'base.apk'
& $aapt2 link -o $baseApk -I $androidJar --manifest $manifestPath -R $resZip `
  --min-sdk-version $minSdk --target-sdk-version $targetSdk `
  --version-code $buildCode --version-name $appVersion --auto-add-overlay
if ($LASTEXITCODE -ne 0) { throw "aapt2 link failed (exit $LASTEXITCODE)" }

Write-Host "==> Compiling Java VPN bridge"
$classesDir = Join-Path $work 'classes'
New-Item -ItemType Directory -Force -Path $classesDir | Out-Null
$javaFiles = Get-ChildItem (Join-Path $androidDir 'src') -Recurse -Filter '*.java' | Select-Object -ExpandProperty FullName
& $javac -encoding UTF-8 -source 11 -target 11 -Xlint:-options -cp $androidJar -d $classesDir @javaFiles
if ($LASTEXITCODE -ne 0) { throw "javac failed (exit $LASTEXITCODE)" }

Write-Host "==> Merging DEX with d8"
$dexDir = Join-Path $work 'dex'
New-Item -ItemType Directory -Force -Path $dexDir | Out-Null
$nshDex = Join-Path $nshExtract 'classes.dex'
$classFiles = Get-ChildItem $classesDir -Recurse -Filter '*.class' | Select-Object -ExpandProperty FullName
& $javaBin -cp $d8Jar com.android.tools.r8.D8 --release --min-api $minSdk --lib $androidJar --output $dexDir $nshDex @classFiles
if ($LASTEXITCODE -ne 0) { throw "d8 failed (exit $LASTEXITCODE)" }
$mergedDex = Join-Path $dexDir 'classes.dex'
if (-not (Test-Path $mergedDex)) { throw "d8 did not produce classes.dex" }

Write-Host "==> Assembling APK"
$unsignedApk = Join-Path $work 'unsigned.apk'
Copy-Item -Force $baseApk $unsignedApk

function Add-ZipFileEntry($archive, [string]$filePath, [string]$entryName) {
  $existing = $archive.GetEntry($entryName)
  if ($existing) { $existing.Delete() }
  [System.IO.Compression.ZipFileExtensions]::CreateEntryFromFile(
    $archive,
    $filePath,
    $entryName,
    [System.IO.Compression.CompressionLevel]::Optimal
  ) | Out-Null
}

$zip = [System.IO.Compression.ZipFile]::Open($unsignedApk, [System.IO.Compression.ZipArchiveMode]::Update)
try {
  Add-ZipFileEntry $zip $mergedDex 'classes.dex'

  $assetsRoot = Join-Path $nshExtract 'assets'
  if (Test-Path $assetsRoot) {
    Get-ChildItem $assetsRoot -Recurse -File | ForEach-Object {
      $rel = $_.FullName.Substring($assetsRoot.Length + 1) -replace '\\','/'
      Add-ZipFileEntry $zip $_.FullName "assets/$rel"
    }
  }

  Add-ZipFileEntry $zip $nshSo "lib/$Abi/libnsh.so"

  $vpnJniSo = Join-Path $androidDir "mio-vpn-jni\dist\$Abi\libmio_vpn.so"
  if (-not (Test-Path $vpnJniSo)) {
    throw "Missing libmio_vpn.so for ABI '$Abi' at $vpnJniSo. Run mio-core/android/mio-vpn-jni/build.ps1 first."
  }
  Add-ZipFileEntry $zip $vpnJniSo "lib/$Abi/libmio_vpn.so"

  $coreMeta = $null
  foreach ($extra in $ExtraLibPaths) {
    if ([string]::IsNullOrWhiteSpace($extra)) { continue }
    if (-not (Test-Path $extra)) { throw "Extra native library not found: $extra" }
    $leaf = Split-Path -Leaf $extra
    Add-ZipFileEntry $zip $extra "lib/$Abi/$leaf"
    if ($leaf -eq 'libconcord.so') {
      $coreMeta = '{"name":"concord","version":"0.1.1","lib":"libconcord.so"}'
    } elseif ($leaf -eq 'libmio_singbox.so') {
      $coreMeta = '{"name":"sing-box","version":"1.14.11","lib":"libmio_singbox.so"}'
    }
  }
  if ($coreMeta) {
    $metaFile = Join-Path $work 'mio-core-meta.json'
    [System.IO.File]::WriteAllText($metaFile, $coreMeta, (New-Object System.Text.UTF8Encoding($false)))
    Add-ZipFileEntry $zip $metaFile 'assets/mio-core-meta.json'
  }
} finally {
  $zip.Dispose()
}

$alignedApk = Join-Path $work 'aligned.apk'
& $zipalign -f -p 4 $unsignedApk $alignedApk
if ($LASTEXITCODE -ne 0) { throw "zipalign failed (exit $LASTEXITCODE)" }

$keystore = $env:ANDROID_KEYSTORE_PATH
$keystorePass = if ($env:ANDROID_KEYSTORE_PASS) { $env:ANDROID_KEYSTORE_PASS } else { 'android' }
$keyAlias = if ($env:ANDROID_KEY_ALIAS) { $env:ANDROID_KEY_ALIAS } else { 'androiddebugkey' }
$keyPass = if ($env:ANDROID_KEY_PASS) { $env:ANDROID_KEY_PASS } else { $keystorePass }

if ([string]::IsNullOrWhiteSpace($keystore) -or -not (Test-Path $keystore)) {
  $keystore = Join-Path $env:USERPROFILE '.android\debug.keystore'
  $keystorePass = 'android'
  $keyAlias = 'androiddebugkey'
  $keyPass = 'android'
  if (-not (Test-Path $keystore)) {
    New-Item -ItemType Directory -Force -Path (Split-Path -Parent $keystore) | Out-Null
    & $keytool -genkeypair -keystore $keystore -storepass android -keypass android `
      -alias androiddebugkey -keyalg RSA -keysize 2048 -validity 10000 `
      -dname "CN=Android Debug,O=Android,C=US" | Out-Null
    if ($LASTEXITCODE -ne 0) { throw "keytool failed creating debug keystore" }
  }
}

$signedApk = Join-Path $OutDir "$appName-android-$Abi.apk"
& $apksigner sign --ks $keystore --ks-pass "pass:$keystorePass" --ks-key-alias $keyAlias --key-pass "pass:$keyPass" --out $signedApk $alignedApk
if ($LASTEXITCODE -ne 0) { throw "apksigner sign failed (exit $LASTEXITCODE)" }

Write-Host "==> Verifying signed APK"
& $apksigner verify $signedApk
if ($LASTEXITCODE -ne 0) { throw "apksigner verify failed (exit $LASTEXITCODE)" }

$xmlDump = & $aapt2 dump xmltree --file AndroidManifest.xml $signedApk | Out-String
if ($xmlDump -notmatch 'extractNativeLibs\([^)]*\)=true') {
  throw "Signed APK does not declare extractNativeLibs=true!"
}
if ($xmlDump -notmatch 'com\.mioproxy\.android\.MioVpnService') {
  throw "Signed APK is missing MioVpnService declaration!"
}
if ($xmlDump -notmatch 'com\.mioproxy\.android\.MioVpnProvider') {
  throw "Signed APK is missing MioVpnProvider declaration!"
}
if ($xmlDump -notmatch 'com\.mioproxy\.android\.MioVpnTileService') {
  throw "Signed APK is missing MioVpnTileService declaration!"
}
if ($xmlDump -notmatch ':vpn') {
  throw "Signed APK is missing :vpn process isolation!"
}

$sizeMb = [Math]::Round((Get-Item $signedApk).Length / 1MB, 2)
Write-Host "OK: $signedApk ($sizeMb MB)"
