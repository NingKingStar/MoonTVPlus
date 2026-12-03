param(
    [string] $Destination,
    [switch] $Offline
)
$ErrorActionPreference = 'Stop'
$app = (Resolve-Path (Join-Path $PSScriptRoot '..')).Path
$native = Join-Path $app 'native/subtitles'
$work = Join-Path $app '.tmp'
$install = Join-Path $work 'ass-installed'
$triplet = Join-Path $install 'x64-windows'
if (!$Destination) { $Destination = Join-Path $app 'target/release/runtime/subtitles' }
$vcpkg = Get-Command 'vcpkg.exe' -ErrorAction SilentlyContinue
if (!$vcpkg -and $env:VCINSTALLDIR) { $vcpkg = Get-Item (Join-Path $env:VCINSTALLDIR 'vcpkg/vcpkg.exe') }
if (!$vcpkg) { throw 'Visual Studio vcpkg was not found in the build shell.' }
$argsInstall = @('install','--triplet','x64-windows',"--x-manifest-root=$native","--x-install-root=$install","--x-buildtrees-root=$work/ass-build","--x-packages-root=$work/ass-packages")
if ($Offline) { $argsInstall += '--no-downloads' }
& $vcpkg @argsInstall
if ($LASTEXITCODE) { throw 'Pinned subtitle dependencies could not be prepared.' }

New-Item -ItemType Directory -Force -Path $Destination | Out-Null
$object = Join-Path $work 'moontv-subtitle-renderer.obj'
$library = Join-Path $work 'moontv-subtitle-renderer.lib'
$shim = Join-Path $Destination 'moontv-ass.dll'
& cl.exe /nologo /O2 /W4 /WX /LD /MD "/I$triplet/include" "/Fo$object" "$native/renderer.c" /link "/OUT:$shim" "/IMPLIB:$library" "/LIBPATH:$triplet/lib" ass.lib
if ($LASTEXITCODE) { throw 'Native subtitle renderer build failed.' }

$pending = [Collections.Generic.Queue[string]]::new()
$visited = @{}
$pending.Enqueue($shim)
while ($pending.Count) {
    $dll = $pending.Dequeue()
    foreach ($line in (& dumpbin.exe /nologo /dependents $dll)) {
        $name = $line.Trim()
        if ($name -notmatch '^[\w.-]+\.dll$' -or $visited[$name]) { continue }
        $visited[$name] = $true
        $from = Join-Path "$triplet/bin" $name
        if (Test-Path -LiteralPath $from -PathType Leaf) {
            Copy-Item -LiteralPath $from -Destination $Destination -Force
            $pending.Enqueue($from)
        }
    }
    if ($LASTEXITCODE) { throw "Could not inspect runtime dependencies of $dll" }
}
$licenses = Join-Path $Destination 'licenses'
New-Item -ItemType Directory -Force -Path $licenses | Out-Null
Get-ChildItem -LiteralPath "$triplet/share" -Directory | ForEach-Object {
    $copyright = Join-Path $_.FullName 'copyright'
    if (Test-Path -LiteralPath $copyright) {
        Copy-Item -LiteralPath $copyright -Destination (Join-Path $licenses ($_.Name + '.txt')) -Force
    }
    $spdx = Join-Path $_.FullName 'vcpkg.spdx.json'
    if (Test-Path -LiteralPath $spdx) {
        Copy-Item -LiteralPath $spdx -Destination (Join-Path $licenses ($_.Name + '.spdx.json')) -Force
    }
}
Write-Output $Destination
