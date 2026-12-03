# MoonTVPlus 1.0.2 for Windows

Extract the Windows x64 portable ZIP to a folder and run `moontvplus.exe`. Keep the `runtime` directory beside the executable.

The default instance is `https://118.89.182.235`. Guests can search public metadata when available. If a guest search finds no match, signing in reruns the same query against sources available to the account. The official build hides the server's original QA source and ships without demo media.

The formal executable shares the former NSH appearance build's local identity. It clears a saved demo startup flag and preserves settings, account sessions, and the old demo library. The former `http://127.0.0.1:19300` connection migrates to the public origin and requests a new login. Other custom server addresses are preserved.

The homepage fetches categories and first pages concurrently and adds cards as sources respond. After confirming the signed-in account's current source list, it can restore up to 12 hours of cached card metadata while refreshing in the background. The cache excludes playback URLs. If recommendations are unavailable, the homepage can show an equivalent catalog section under its catalog label. A first launch without a cache still needs the network.

## Rebuild

Use Windows x64 Visual Studio Developer PowerShell with the repository's pinned Rust toolchain and Visual Studio vcpkg. Generate the local fixture media with `node scripts/generate-media.mjs` from `apps/desktop-nsh`. Build from that directory with:

```powershell
./scripts/build-windows-trial.ps1 -Official -Check -GuestOrigin https://118.89.182.235
```

The executable is `target/release/moontvplus.exe`. The same build prepares the native helper binaries and license files under `target/release/runtime`.
