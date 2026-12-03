# Windows 独立桌面绘制检查

在开发者命令行中从 `apps/desktop-nsh` 运行。需要已完成带媒体补丁的试用构建、仓内离线依赖、Python 3 和 PowerShell。检查器在 `.tmp/hidden-surface-review` 创建独立的 NSH 和应用源码副本。仅在副本中开启 Direct2D 离屏读回和页面驱动；日常 exe 与试用 release 不包含这些入口。

```powershell
py -3 tests/visual/prepare.py
$env:CARGO_TARGET_DIR = (Resolve-Path target).Path
cargo build --offline --manifest-path .tmp/hidden-surface-review/app/Cargo.toml --bin moontv-qa-frame
powershell -NoProfile -ExecutionPolicy Bypass -File tests/visual/run-hidden.ps1
```

每轮在独立 Windows 桌面和新建的临时用户资料中运行。PNG 原子写入后才进入下一帧；失败位置记录在本轮 `failure.txt`，完成状态写入 `complete.txt`。仅复测播放链时给该次进程设置 `MOONTV_QA_PLAYBACK_ONLY=1`。设置 `MOONTV_VISUAL_CONTRACT=1` 后运行 `node tests/contract/isolated-run.mjs`，可在受控实例中追加账号页面的绘制检查。账号来自同一次启动的回环实例。

授予测试的字幕文件通过正常解析器和同一个视频字幕层载入。文件选择窗口、人工听感、物理显示器切换和公网数据源另验。[仓内证据索引](../../docs/screenshots/windows-verification/native/README.md)
