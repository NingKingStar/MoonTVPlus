# 无边框窗口与自绘标题栏（0.9.0）

## 结论

采用 NSH 0.6.1 的 **`TitleBarStyle::Hidden`**，不是 `transparent`：

- 隐藏系统标题栏，保留系统窗口边框、非客户区缩放、Aero Snap/贴边和最大化语义。
- NSH 在隐藏标题条上绘制 Windows 11 风格的最小化/最大化(还原)/关闭，命中区为 46pt 宽、标题条高度 40pt（≥ 46×32）；关闭悬停由 NSH/Windows 处理。
- 应用只画 40pt 条内的左侧品牌/版本；右侧预留 3×46pt 给 NSH 的原生 caption 按钮，不重复绘制。

## 当前 revision 的可行调用

`AppOptions` 没有 `title_bar` 字段，但主窗口可运行时设置属性：

```rust
use nsh_core::{
    desktop::{TitleBarOptions, TitleBarStyle, WindowAttributes},
    element::desktop::current_window,
};

let window = current_window();
let mut title_bar = TitleBarOptions::default();
title_bar.style = TitleBarStyle::Hidden;
title_bar.height = Some(nsh_core::geometry::Points(40.0));
let mut attributes = WindowAttributes::default();
attributes.title_bar = Some(title_bar);
window.set(attributes);
```

`WindowRef::set` 发出 `DesktopCommand::SetAttributes`；`TitleBarOptions` 是 `#[non_exhaustive]`，所以先用 `default()` 再改字段。当前实现放在 `Shell` 的 `effect` 中，只执行一次；日志记 `window_chrome {"style":"hidden","height":40}`。

标题条内容：

```
view().h(40).window_drag(true) // HTCAPTION：拖动 + 双击最大化/还原 + 右键系统菜单
  ├─ 品牌 M / MoonTVPlus / v0.9.0
  ├─ flex spacer
  └─ 138pt 右侧留白（NSH 画 3 个 caption 按钮）
```

全屏播放时标题条高度变为 0（`PlayerState.fullscreen`）；非全屏播放仍保留 40pt 条。系统窗口进入全屏时 `framed_attrs` 返回 none，NSH 也不画 caption。

## 与腾讯视频/爱奇艺的差异

- 腾讯视频/爱奇艺通常完全接管窗口：去掉原生非客户区，用 `WM_NCHITTEST` 自算拖动/缩放/贴边，自己画三个按钮；这能精确控制视觉，但重实现 Snap、最大化布局、DPI 和系统手势，回归风险高。
- 本项目用 `TitleBarStyle::Hidden`：系统仍负责非客户区缩放、贴边、Snap、最大化/还原和 Snap Layouts；NSH 画系统风格按钮。我们控制 40pt 条的品牌、留白和全屏隐藏。视觉上接近，但按钮是 NSH/Windows 绘制，不是应用逐像素绘制。

## 验证与边界

- 普通窗口：标题条 40pt、左侧品牌/版本、右侧原生三按钮，见 `54-window-titlebar.png`。
- 最大化：`SC_MAXIMIZE` 后仍保留自绘条与原生按钮，见 `55-window-maximized.png`。
- 窄窗：1350×1000 物理（约 900×667 逻辑）下标题和按钮不重叠，见 `56-window-narrow.png`。
- 拖动/双击最大化/边缘缩放/贴边由 NSH Hidden 的 HTCAPTION 与非客户区边框实现；本轮用后台消息不能完整模拟真实鼠标手势，仍需用户手测。
- 未验证：混合 DPI、多屏、触摸屏/触控笔、最大化后任务栏/工作区变化；没有启用 `transparent`，也没有改成 frameless `WM_NCHITTEST` 自管。
