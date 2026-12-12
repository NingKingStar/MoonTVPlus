# nTV 首页封面与登录播放验收 / Hero and playback checks

## 中文

### 运营边界

未设置 `HOME_HERO_IMAGE_HOSTS` 时维持原有 CMS 海报和可选 TMDB 横图策略。此模式只检查 URL 语法，不能证明图片可用。启用前须确认主机允许下载和公开再分发。用逗号分隔精确域名，不接受通配符、端口或 URL。无需 TMDB 密钥。已配置密钥时，仅在图片主机也获准后才会预检 TMDB 横图。

在普通片源模式下，受保护的 `/api/cron/<口令>?scope=hero` 在下一次符合条件的 UTC 日刷新执行预检。启用自动发布才会更新公开榜。沿用 `DESKTOP_GUEST_SOURCE_KEYS` 与已启用普通源的交集，按规范化片名和年份匹配。榜单缺年份时，候选年份必须唯一。保留原分类、人工置顶和隐藏规则。每轮最多 24 次串行尝试，给需迁入的旧远程图预留次数，每部最多两个不同主机。网络窗口 30 秒，单次最多 3.5 秒，仅允许无凭据、无查询参数和片段的 HTTPS 443。仅使用公有 IPv4，拒绝混合特殊地址的 DNS 结果，将连接固定到已检查的地址并校验原域名 TLS。拒绝跳转。遇 401、403、418 或 429 后本轮停用该主机。

图片上限 8 MiB 和 3200 万像素。JPEG、PNG、WebP 转成按内容哈希存放的 WebP。CMS 竖图保留比例。确保存储卷持久且有余量，预览图也会占空间，未引入自动清理。公开订阅与图片 GET 不探测上游。已有榜每日最多换两部，同名不同年也占名额。全部失败或不足以保留有效席位时保留旧快照，专用 cron 返回 503，可重试。旧远程 URL 可能仍然不可用。首发允许少于六条。语义和版权仍需来源审核。

### 本机复验

在无本地环境文件、已安装锁定依赖的隔离树根目录，用 Node 24、独立 Redis 可执行文件和合成 HLS 目录运行。不要连接现有 Redis。所需媒体为 `index.m3u8` 和相对路径 `index0.ts` 等分片。以下路径对应本机已核对的测试工具与只读合成媒体。

```powershell
$redis = Join-Path $env:TEMP 'MoonTVPlus-Redis-verified-0ee3bd56/bin/Redis-8.12.1-Windows-x64-msys2/redis-server.exe'
$media = 'C:\project\MoonTVPlus\apps\desktop-nsh\media\ts'
node scripts/check-home-hero.cjs $redis $media
```

默认自动收尾。加 `--serve` 保持回环服务，按回车关闭并清理临时数据。输入端模拟榜单、CMS、DNS 和 HTTPS 传输。实际 Next.js、Redis、登录、cron、Sharp 和接口参与验证。检查六条顺序和像素、游客 401、授权选项与详情、HLS 和 TS 可读、旧榜失效保护与轮换。未验证真实外网 TLS、真实图片或原生播放。

### 用户手验

1. 用上面的命令加 `--serve`，等待 Ready，打开 [匿名订阅](http://127.0.0.1:18474/api/home-hero)。应有六条、六个同源哈希图片地址。旧桌面快捷方式的 `start-exact-fixture.ps1` 固定检出 `d9a9c45c` 并走上传，不能验本轮代码。
2. 仅使用原有 `cover-review/native-loopback/moontv-native-loopback-hero.exe` 手验版。用户在单独的新终端中将 `APPDATA`、`LOCALAPPDATA` 和 `MOONTV_DATA_DIR` 都设为本轮打印的临时 profile 路径，再手动打开该测试程序。确认实例为 `http://127.0.0.1:18474`，勿使用正式客户端或真实账号。
3. 首页应按订阅顺序绘制六张不同色块。游客点播应提示登录。用脚本标明的临时 login.json 中的测试账号登录，顺序不变，点播后应出现合成画面首帧。关闭测试窗口和单独终端，再回到脚本按回车。

## English

### Operating limits

Leaving `HOME_HERO_IMAGE_HOSTS` unset preserves CMS and optional TMDB URL selection. Syntax alone does not establish availability. Approve download and public redistribution rights first. Supply exact comma-separated hostnames without wildcards, ports or URLs. No TMDB key is required. If configured, a TMDB backdrop also needs image host approval.

In ordinary CMS mode the protected `/api/cron/<password>?scope=hero` runs preflight on the next eligible UTC daily refresh. Public changes require automatic publishing. Only enabled ordinary sources listed in `DESKTOP_GUEST_SOURCE_KEYS` qualify. Match normalized title and year, requiring a single candidate year when absent from the chart. Existing category rules, pins and exclusions apply. Each run allows 24 serial attempts including reserved attempts for remote chart migration, at most two distinct hosts per work. The network window is 30 seconds with 3.5 seconds per attempt. Only HTTPS 443 without credentials, queries or fragments qualifies. Use public IPv4 only, reject mixed special DNS results, pin the checked address and validate TLS against the original hostname. No redirects. Stop using a host for this run after 401, 403, 418 or 429.

JPEG, PNG and WebP inputs are limited to 8 MiB and 32 million pixels. Store content-hashed WebP, preserving CMS poster proportions. Provision persistent storage for previews too. No automatic deletion is included. Public feed and image GETs never probe upstreams. Existing charts change by at most two works daily, including remakes. If all fail or visible slots cannot be retained, the old snapshot remains and the dedicated cron returns 503 for retry. Old remote URLs may still be unavailable. Initial publication may contain fewer than six works. Rights and semantic accuracy still need source review.

### Local verification

Run the PowerShell block above from an isolated checkout with locked dependencies, Node 24 and no local environment files. Supply a standalone Redis executable and synthetic HLS directory with `index.m3u8` and relative `index0.ts` style segments. Never connect to an existing Redis. The example uses this machine's verified test binary and read-only synthetic media.

Default runs clean up automatically. Add `--serve` to hold the loopback servers until Enter. Only chart, CMS, DNS and HTTPS transport inputs are simulated. Real Next.js, Redis, login, cron, Sharp and routes check six ordered items and pixels, guest 401, signed-in options and details, readable HLS and TS, failure retention and rotation. External TLS, real images and native playback remain unverified.

### Manual checks for the user

1. Add `--serve`, wait for Ready and open the [anonymous feed](http://127.0.0.1:18474/api/home-hero). Expect six items and six same-origin hashed images. The old desktop shortcut uses `start-exact-fixture.ps1` pinned to `d9a9c45c` and uploads images, so it cannot verify this change.
2. Use only the existing `cover-review/native-loopback/moontv-native-loopback-hero.exe` test build. In a separate fresh terminal, set `APPDATA`, `LOCALAPPDATA` and `MOONTV_DATA_DIR` to the temporary profile printed for this run before manually opening that binary from the terminal. Confirm `http://127.0.0.1:18474`. Avoid release clients and real accounts.
3. Expect six distinct colors in feed order, a login prompt on guest playback, unchanged order after signing in with the disposable login.json account, then a synthetic first frame. Close the test window and separate shell, then press Enter in the script terminal.


## 隔离验证记录 / Isolated verification record

以 `d9a9c45c` 为基准。4 个 Jest 套件共 25 项、变更文件 ESLint、全项目类型检查、本机 Next.js 构建与回环 HTTP 脚本通过。Kettu 浏览器打开匿名订阅返回 200，六张合成海报均解码为 720×1080。六条 Rust 反序列化记录属于旧输入，本轮未运行原生客户端或重验 Rust。

Windows 默认打包因符号链接权限失败。仅在隔离树改用离线平铺安装，将没有声明文件的顶层 `@types/minimatch` 空包目录改名为 `.minimatch-stub`，未改锁文件。早期构建中原有 Bangumi 日历请求超时。最终用临时 Node 预加载脚本阻断非回环连接和 fetch 后重跑，159 页生成成功。未验证 Linux 镜像。

Based on `d9a9c45c`. All 25 tests across four Jest suites, changed-file ESLint, project type checking, the local Next.js build and loopback HTTP checks passed. Kettu's browser received HTTP 200 on the anonymous feed and decoded six synthetic 720×1080 posters. Earlier Rust deserialization evidence used previous inputs. Neither Rust nor the native client was exercised here.

Default Windows packaging failed on symlink permissions. Only in this checkout, offline hoisted installation and renaming the top-level declaration-free `@types/minimatch` stub directory to `.minimatch-stub` resolved packaging without lockfile changes. An existing Bangumi calendar request timed out during an earlier build. A temporary Node preload blocked non-loopback connections and fetch on the final run, which generated 159 pages. No Linux image was tested.
