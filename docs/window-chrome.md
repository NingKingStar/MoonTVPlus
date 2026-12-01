# 无边框窗口、首启尺寸与播放页标题条（0.9.2）

## 结论

- 自绘标题条继续用 NSH 0.6.1 的 **`TitleBarStyle::Hidden`**，不是 `transparent`：保留系统非客户区缩放、Aero Snap/贴边、最大化和 Snap Layouts。
- 首次启动按**主显示器工作区的 80%** 取窗口尺寸，居中；最小内容尺寸 **1100×700pt**；之后用 NSH `WindowState.placement` 记住最近的位置/尺寸/最大化状态。
- 标题条不再显示版本号；版本只在「设置 → 关于」里。
- 播放页的标题条与播放器 chrome 一起隐藏；全屏时全部隐藏。播放页使用 `WindowFrameStyle::None`，避免 NSH 在窗口右上角继续画系统 caption 按钮。

## 首启与记忆

Shell 启动 effect：

```rust
let mut attributes = WindowAttributes::default();
attributes.min_size = Some(Some(Size::new(Points(1100.0), Points(700.0))));
window.set(attributes);
window.set_placement(load_window_placement());
```

`load_window_placement()` 的顺序：

1. 读 `Storage` 的 `moontv.nsh.window.v1`；JSON 能解析、尺寸不小于 1100×700 时使用；
2. 保存的状态若是 `WindowMode::FullScreen`，降级为 `Normal` 并使用 NSH 给出的正常窗口 bounds；
3. 否则取主显示器 `visible_bounds`（工作区，已扣任务栏）的 80%，居中，再 clamp 到工作区和最小尺寸；
4. 最后兜底 1440×900。

另一个 effect 在 `window.state()` 变化时把 `state.placement` 写回 `Storage`。只写本机存储，不写远程账号，不发请求。

实测 150% 缩放下工作区约 2560×1390，首启窗口 2066×1103；缩小到 1100×700pt 时内容区约 1650×1050 物理像素；重启后恢复上次 1672×1063 的外框尺寸。

## 标题条

```
view().h(40).window_drag(true)   // HTCAPTION：拖动/双击最大化/右键系统菜单
  ├─ M 标记 / MoonTVPlus         // 不再有 v0.9.x
  ├─ flex spacer
  └─ 138pt 右侧留白（窗口态由 NSH 画 3 个 caption）
```

- 普通页面标题条固定 40pt。
- 进入播放页后，标题条跟随 `player_top_chrome`；鼠标移动显示，静止 3 秒隐藏（暂停也隐藏）。
- 隐藏时应用标题条高度 0，同时把 NSH 的 `title_bar.height` 设为 0.1pt。0 会被 NSH `title_bar_height()` 过滤成 `None`，反而回退到默认 32pt，必须用大于 0 的极小值。
- 播放页整段使用 `WindowFrameStyle::None`。NSH 的 caption 绘制不检查标题条高度是否为 0；只有去掉 frame 才能让右上角三个系统按钮一起消失。播放页显示标题条时也不显示系统 caption，关闭/最小化用系统快捷键或返回。
- 非播放页恢复 `WindowFrameStyle::Default`，最大化/还原/关闭和窗口边框保持系统行为。

进入/离开播放页会有一次 frame 切换，窗口外框可能变化约 9 物理像素；播放页内部显示/隐藏标题条不再切换 frame，避免每 3 秒改变窗口尺寸。

## 最大化与全屏

- 最大化：仍保留 40pt 自绘标题条和右侧 caption；窗口贴住工作区，标题条不被裁切。实测 `SC_MAXIMIZE` 后完整可见。
- 播放全屏：`WindowMode::FullScreen`，标题条 0，frame 无 caption；顶部/底部覆盖层由播放器自己控制，进入全屏先全部隐藏。
- **Esc 退全屏**：`toggle_fullscreen_esc` 先置 `PlayerFullscreenExiting` 防窗口状态同步把全屏状态写回 true，再显式恢复顶部/底部；自绘标题条由 `titlebar_visible` 的 dynamic 包装恢复。2.5 秒后统一隐藏。0.9.2 修复了 0.9.1 中 Esc 后标题条不出现的问题。
- 退出播放页：`frame` 回到 `Default`，标题条无条件恢复 40pt；68 验证回首页正常。
- 最大化与播放全屏是两个状态：退出全屏恢复 `Normal`，使用 NSH 记住的正常窗口 bounds，不把全屏尺寸写回普通窗口。

## DPI

布局使用 NSH 的 point 尺寸，窗口宽度和 `columns()` 由 `window().width` 推导；进度条宽度在 `on_layout` 更新，没有把宽度写死成物理像素。150% 下首启、最大化、1100×700 最小窗都能正常换行/缩放，未发现字体或卡片需要额外重算的缓存宽度。

100%/125%/200% 未在本机实际切换（会改动用户显示设置）；只做了同一套逻辑的静态检查，需在目标机器上补截图。

## 与腾讯视频/爱奇艺的差异

腾讯视频/爱奇艺通常完全接管窗口：去掉原生非客户区，用 `WM_NCHITTEST` 自算拖动/缩放/贴边，自己画按钮。本项目保留 NSH Hidden + 系统非客户区，播放页再去 frame；视觉接近，但系统 caption 的所有权和窗口过渡由 NSH/Windows 决定。

## 验证与边界

- `57-window-first-150.png`：150% DPI 首启 80% 工作区、居中、首次连接页、无标题条版本号。
- `58-window-maximized-092.png`：最大化后 40pt 标题条完整。
- `59-window-minimum-1100x700.png`：内容区 1100×700pt 的最小窗，标题条和卡片不重叠。
- 后台消息验证了 80% 首启、位置/尺寸记忆、最小尺寸、最大化标题条、Esc 后标题条/顶部/底部 2.5 秒恢复与隐藏、暂停 3 秒隐藏、全屏顶部/底部独立显示、回首页 frame 恢复；真实拖动、双击最大化、边缘缩放、Snap 分屏仍需手测。
- 未验证：100/125/200% 实际 DPI、多屏/混合 DPI、触摸、最大化后任务栏变化、播放页 frame 切换的肉眼闪烁。
