param([Parameter(Mandatory)][string]$Destination)
$ErrorActionPreference = 'Stop'
$app=(Resolve-Path (Join-Path $PSScriptRoot '..')).Path
$root=Join-Path $app 'native/anime4k'
$work=Join-Path $app '.tmp/anime4k'
New-Item -ItemType Directory -Force $work,$Destination | Out-Null
$fxc=(Get-Command fxc.exe -ErrorAction SilentlyContinue).Source
if(!$fxc){$fxc=Join-Path $env:WindowsSdkVerBinPath 'x64/fxc.exe'}
& node "$root/shaders.cjs" $work
if($LASTEXITCODE){throw 'Anime4K coefficient extraction failed'}
$names=@(0..7 | ForEach-Object {"pass$_"})+@('combine','resample')
$header = @()
$programs = @()
foreach($n in $names){
    $source = if($n.StartsWith('pass')) { "$work/$n.hlsl" } else {"$root/$n.hlsl"}
    & $fxc /nologo /O3 /T cs_5_0 /E main /Vn "code_$n" /Fh "$work/$n.h" $source
    if($LASTEXITCODE){throw "Unable to compile $n"}
    $header += "#include `"$n.h`""
    $programs += "{code_$n,sizeof(code_$n)}"
}
$header += 'static const struct { const BYTE* data; size_t size; } programs[] = {'+($programs -join ',')+'};'
[IO.File]::WriteAllLines("$work/bytecode.h", [string[]]$header)
& cl.exe /nologo /EHsc /O2 /std:c++17 /MD /LD "/I$work" "/Fo$work/filter.obj" "$root/filter.cpp" "/Fe$Destination/moontv-anime4k.dll" /link "/IMPLIB:$work/moontv-anime4k.lib"
if($LASTEXITCODE){throw 'Unable to compile native Anime4K pipeline'}
$licenses=Join-Path $Destination 'licenses'
New-Item -ItemType Directory -Force $licenses | Out-Null
Copy-Item -LiteralPath "$app/../../node_modules/anime4k-webgpu/LICENSE.md" -Destination "$licenses/anime4k-webgpu-1.0.0.txt"
