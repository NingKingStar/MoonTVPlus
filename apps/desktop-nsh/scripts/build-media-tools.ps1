param([Parameter(Mandatory)][string]$Destination,[switch]$Offline)
$ErrorActionPreference = 'Stop'
$app = (Resolve-Path (Join-Path $PSScriptRoot '..')).Path
$work = Join-Path $app '.tmp'
$install = Join-Path $work 'media-installed'
$triplet = Join-Path $install 'x64-windows'
$vcpkg = Get-Command vcpkg.exe -ErrorAction SilentlyContinue
if (!$vcpkg -and $env:VCINSTALLDIR) { $vcpkg = Get-Item (Join-Path $env:VCINSTALLDIR 'vcpkg/vcpkg.exe') }
if (!$vcpkg) { throw 'Visual Studio vcpkg is required for the media tools.' }
$argsInstall = @('install','--triplet','x64-windows',"--x-manifest-root=$app/native/media","--x-install-root=$install","--x-buildtrees-root=$work/media-build","--x-packages-root=$work/media-packages")
if ($Offline) { $argsInstall += '--no-downloads' }
& $vcpkg @argsInstall
if ($LASTEXITCODE) { throw 'Could not prepare the pinned media tools.' }
New-Item -ItemType Directory -Force -Path $Destination | Out-Null
$source = Join-Path $triplet 'tools/ffmpeg'
foreach ($tool in 'ffprobe.exe','ffmpeg.exe') {
    Copy-Item -LiteralPath (Join-Path $source $tool) -Destination $Destination -Force
}
# vcpkg_copy_tools copies the release DLL closure alongside both commands.
Get-ChildItem -LiteralPath $source -Filter '*.dll' -File | Copy-Item -Destination $Destination -Force
$licenses = Join-Path $Destination 'licenses'
New-Item -ItemType Directory -Force -Path $licenses | Out-Null
Get-ChildItem -LiteralPath "$triplet/share" -Directory | ForEach-Object {
    foreach ($file in 'copyright','vcpkg.spdx.json') {
        $path=Join-Path $_.FullName $file
        if (Test-Path -LiteralPath $path -PathType Leaf) { Copy-Item -LiteralPath $path -Destination (Join-Path $licenses ($_.Name+'-'+$file)) -Force }
    }
}
foreach ($tool in 'ffprobe.exe','ffmpeg.exe') {
    $version = & (Join-Path $Destination $tool) -version
    if ($LASTEXITCODE -or !$version -or !($version -match '--enable-schannel') -or ($version -match '--enable-(gpl|nonfree)')) { throw "Unusable or unexpected $tool configuration" }
}
