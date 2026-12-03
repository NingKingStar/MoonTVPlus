param([Parameter(Mandatory)][string]$Destination,[switch]$Offline)
$ErrorActionPreference='Stop'
$app=(Resolve-Path (Join-Path $PSScriptRoot '..')).Path
$work=Join-Path $app '.tmp'
$install=Join-Path $work 'filter-installed'
$root=Join-Path $app 'native/manifest-filter'
$argsInstall=@('install','--triplet=x64-windows',"--x-manifest-root=$root","--x-install-root=$install","--x-buildtrees-root=$work/filter-build","--x-packages-root=$work/filter-packages")
if($Offline){$argsInstall+='--no-downloads'}
& vcpkg @argsInstall
if($LASTEXITCODE){throw 'Manifest filter dependency setup failed.'}
$destinationPath=(Resolve-Path $Destination).Path
$triplet=Join-Path $install 'x64-windows'
& cl.exe /nologo /O2 /MD /std:c11 "/I$triplet/include" "/Fo$work/manifest-filter.obj" "/Fe$destinationPath/moontv-manifest-filter.exe" "$root/filter.c" /link "$triplet/lib/qjs.lib" ws2_32.lib bcrypt.lib advapi32.lib
if($LASTEXITCODE){throw 'Manifest filter build failed.'}
$licenses=Join-Path $destinationPath 'licenses'
New-Item -ItemType Directory -Force $licenses | Out-Null
foreach($f in 'copyright','vcpkg.spdx.json'){
    Copy-Item -LiteralPath "$triplet/share/quickjs-ng/$f" -Destination (Join-Path $licenses "quickjs-ng-$f") -Force
}
