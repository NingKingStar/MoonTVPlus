# MoonTVPlus 1.0.0 for Windows

Extract the Windows x64 portable ZIP to a folder and run `moontvplus.exe`. Keep the `media` and `runtime` directories beside the executable.

The default instance is `https://118.89.182.235`. Guests can search and browse the public original catalog. Signing in with a MoonTVPlus account enables the instance sources available to that account. Source availability varies with the upstream service.

The formal executable shares the former NSH appearance build's local identity. On first startup, the official build moves the former `http://127.0.0.1:19300` connection to the public origin and requests a new login. Locally stored data for the former origin remains on disk. Other custom server addresses are preserved.

## Rebuild

Use Windows x64 Visual Studio Developer PowerShell with the repository's pinned Rust toolchain and Visual Studio vcpkg. Generate the local fixture media with `node scripts/generate-media.mjs` from `apps/desktop-nsh`. Build from that directory with:

```powershell
./scripts/build-windows-trial.ps1 -Official -Check -GuestOrigin https://118.89.182.235
```

The executable is `target/release/moontvplus.exe`. The same build prepares the native helper binaries and license files under `target/release/runtime`.
