param(
    [string]$NshCheckout,
    [string]$GuestOrigin,
    [switch]$Official,
    [switch]$Offline,
    [switch]$Check
)

$ErrorActionPreference = 'Stop'
if ($Official -and !$GuestOrigin) { throw 'An official release requires a guest origin.' }
$binary = if ($Official) { 'moontvplus' } else { 'moontv-appearance-trial' }
if ($GuestOrigin) {
    $uri = $null
    if (![uri]::TryCreate($GuestOrigin, [UriKind]::Absolute, [ref]$uri) -or
        $uri.Scheme -ne 'https' -or !$uri.Host -or $uri.IsLoopback -or
        $uri.UserInfo -or $uri.Query -or $uri.Fragment -or $uri.AbsolutePath -ne '/') {
        throw 'GuestOrigin must be a public HTTPS origin without credentials or a path'
    }
    $env:MOONTV_DEFAULT_INSTANCE = $uri.GetLeftPart([UriPartial]::Authority)
    $env:MOONTV_DESKTOP_GUEST_BASE = $env:MOONTV_DEFAULT_INSTANCE
}

$app = (Resolve-Path (Join-Path $PSScriptRoot '..')).Path
$scratch = Join-Path $app '.tmp/paused-seek'
$backend = Join-Path $scratch 'nsh-media'
$backendPatch = Join-Path $app 'patches/nsh-0.6.1-windows-trial-media.patch'
$revision = '2f51d8611677c8a6bbad937b39756e8d0cc45350'
$cargoNetwork = @()
if ($Offline) { $cargoNetwork += '--offline' }

function Invoke-Checked([string]$Command, [string[]]$Arguments) {
    & $Command @Arguments
    if ($LASTEXITCODE -ne 0) { throw "$Command failed ($LASTEXITCODE)" }
}

if (!(Test-Path -LiteralPath $backend)) {
    New-Item -ItemType Directory -Force -Path $scratch | Out-Null
    if (!$NshCheckout -and (Test-Path (Join-Path $scratch 'nsh/.git'))) { $NshCheckout = Join-Path $scratch 'nsh' }
    if (!$NshCheckout) { $NshCheckout = 'https://github.com/longbridge/nsh.git' }
    Invoke-Checked git @('clone', '--no-checkout', $NshCheckout, $backend)
    Invoke-Checked git @('-C', $backend, 'checkout', '--detach', $revision)
}
if ((Invoke-Checked git @('-C', $backend, 'rev-parse', 'HEAD')) -ne $revision) {
    throw "Unexpected NSH revision at $backend"
}
$expected = [IO.File]::ReadAllText($backendPatch).Replace("`r`n", "`n").TrimEnd()
$diffArgs = @('-C', $backend, 'diff', 'HEAD', '--no-color', '--no-ext-diff')
$actual = (Invoke-Checked git $diffArgs) -join "`n"
if (!$actual) {
    Invoke-Checked git @('-C', $backend, 'apply', '--check', $backendPatch)
    Invoke-Checked git @('-C', $backend, 'apply', $backendPatch)
    $actual = (Invoke-Checked git $diffArgs) -join "`n"
}
if ($actual -ne $expected -or (Invoke-Checked git @('-C', $backend, 'ls-files', '--others', '--exclude-standard'))) {
    throw "Unexpected changes in the isolated NSH checkout at $backend"
}

$buildApp = Join-Path $scratch ('build-' + [guid]::NewGuid().ToString('N'))
New-Item -ItemType Directory -Path $buildApp | Out-Null
foreach ($item in 'src', 'assets', 'keys', 'Cargo.toml', 'Cargo.lock', 'rust-toolchain.toml', 'tests') {
    Copy-Item -LiteralPath (Join-Path $app $item) -Destination $buildApp -Recurse
}
$manifest = Join-Path $buildApp 'Cargo.toml'
$contents = [IO.File]::ReadAllText($manifest)
$contents = $contents.Replace('default-run = "moontv-native"', "default-run = `"$binary`"")
$contents = $contents -replace '(?m)(?<=^name = ")moontv-native(?="\r?$)', $binary
$contents += "`n[lib]`nname = `"moontv_native`"`npath = `"src/lib.rs`"`n"
$contents += "`n[patch.`"https://github.com/longbridge/nsh`"]`n"
foreach ($crate in 'nsh-base', 'nsh-core', 'nsh-engine', 'nsh-macros', 'nsh-testing', 'nsh-platform-windows', 'nsh-updater') {
    $contents += "$crate = { path = `"../nsh-media/crates/$crate`" }`n"
}
[IO.File]::WriteAllText($manifest, $contents)
$releaseMarker = if ($Official) { '    println!("cargo:rustc-env=MOONTV_OFFICIAL_RELEASE=1");' }
[IO.File]::WriteAllText((Join-Path $buildApp 'build.rs'), "fn main() {`n    println!(`"cargo:rustc-cfg=moontv_trial_media`");`n$releaseMarker`n}`n")

$previousTarget = $env:CARGO_TARGET_DIR
if (!$previousTarget) { $env:CARGO_TARGET_DIR = Join-Path $app 'target' }
$previousAssRuntime = $env:MOONTV_ASS_TEST_RUNTIME
$previousMedia = $env:MOONTV_MEDIA_DIR
$previousTools = $env:MOONTV_MEDIA_TOOLS_TEST
$mediaTools = Join-Path $env:CARGO_TARGET_DIR 'release/runtime/media'
& (Join-Path $PSScriptRoot 'build-media-tools.ps1') -Destination $mediaTools -Offline:$Offline
& (Join-Path $PSScriptRoot 'build-manifest-filter.ps1') -Destination $mediaTools -Offline:$Offline
& (Join-Path $PSScriptRoot 'build-anime4k.ps1') -Destination $mediaTools
$env:MOONTV_MEDIA_TOOLS_TEST = $mediaTools
$subtitleRuntime = Join-Path $env:CARGO_TARGET_DIR 'release/runtime/subtitles'
& (Join-Path $PSScriptRoot 'build-subtitles.ps1') -Destination $subtitleRuntime -Offline:$Offline
$env:MOONTV_ASS_TEST_RUNTIME = $subtitleRuntime
Push-Location $buildApp
try {
    if ($Check) {
        $env:MOONTV_MEDIA_DIR = Join-Path $app 'media'
        Invoke-Checked cargo @('fmt', '--check')
        Invoke-Checked cargo (@('clippy', '--manifest-path', $manifest, '--all-targets') + $cargoNetwork + @('--', '-D', 'warnings'))
        Invoke-Checked cargo (@('test', '--manifest-path', $manifest) + $cargoNetwork)
    }
    Invoke-Checked cargo (@('build', '--manifest-path', $manifest, '--release') + $cargoNetwork)
    Write-Output (Join-Path $env:CARGO_TARGET_DIR "release/$binary.exe")
} finally {
    Pop-Location
    $env:MOONTV_ASS_TEST_RUNTIME = $previousAssRuntime
    $env:MOONTV_MEDIA_DIR = $previousMedia
    $env:MOONTV_MEDIA_TOOLS_TEST = $previousTools
    $env:CARGO_TARGET_DIR = $previousTarget
}
