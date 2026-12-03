param(
    [Parameter(Mandatory)][string]$Version,
    [Parameter(Mandatory)][string]$ReleaseDirectory,
    [Parameter(Mandatory)][string]$OutputDirectory
)
$ErrorActionPreference = 'Stop'
if ($Version -notmatch '^(0|[1-9]\d*)\.(0|[1-9]\d*)\.(0|[1-9]\d*)$') { throw 'Expected stable Windows version' }
$source = (Resolve-Path -LiteralPath $ReleaseDirectory).Path
$destination = (Resolve-Path -LiteralPath $OutputDirectory).Path
if (!(Test-Path -LiteralPath "$source/moontvplus.exe" -PathType Leaf) -or
    !(Test-Path -LiteralPath "$source/runtime" -PathType Container)) { throw 'Incomplete Windows release directory' }
if ($destination -eq $source -or $destination.StartsWith("$source\", [StringComparison]::OrdinalIgnoreCase)) { throw 'Output must be outside the release directory' }
$allowed = 'moontvplus.exe','runtime','README.txt','BUILD.txt'
if (Get-ChildItem -LiteralPath $source -Force | Where-Object Name -NotIn $allowed) { throw 'Unexpected content in release root' }
if ((Get-Item -LiteralPath $source).Attributes -band [IO.FileAttributes]::ReparsePoint) { throw 'Redirected release root' }
if (Get-ChildItem -LiteralPath $source -Force -Recurse | Where-Object { $_.Attributes -band [IO.FileAttributes]::ReparsePoint }) { throw 'Redirected release file' }
$filename = "MoonTVPlus-$Version-Windows-x64-portable.zip"
$archive = Join-Path $destination $filename
Add-Type -AssemblyName System.IO.Compression.FileSystem
[IO.Compression.ZipFile]::CreateFromDirectory($source, $archive, [IO.Compression.CompressionLevel]::Optimal, $true)
$hash = (Get-FileHash -LiteralPath $archive).Hash
"$hash  $filename"
