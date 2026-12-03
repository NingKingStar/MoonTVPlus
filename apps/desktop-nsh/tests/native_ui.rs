use nsh_core::{
    element::Root,
    geometry::{px, size},
};
use nsh_engine::EngineConfig;
use nsh_testing::Headless;
use std::{fs, process::Command};

/// Run a differently named child so the shipped trial route and theme switch
/// are exercised. All disk-based caches/logs live next to this disposable copy;
/// NSH itself supplies a fresh in-memory storage host.
#[test]
fn trial_navigation_and_themes() {
    // Guest builds are exercised against a disposable instance by the contract runner.
    if option_env!("MOONTV_DESKTOP_GUEST_BASE").is_some()
        && std::env::var_os("MOONTV_CONTRACT_BASE").is_none()
    {
        return;
    }
    let exe = std::env::current_exe().unwrap();
    if exe
        .file_stem()
        .is_none_or(|s| s != "moontv-appearance-trial")
    {
        let dir = std::env::temp_dir().join(format!(
            "moontv-ui-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        fs::create_dir(&dir).unwrap();
        let copy = dir.join("moontv-appearance-trial.exe");
        fs::copy(&exe, &copy).unwrap();
        let result = Command::new(copy)
            .arg("--exact")
            .arg("trial_navigation_and_themes")
            .arg("--nocapture")
            .env("LOCALAPPDATA", &dir)
            .env("APPDATA", &dir)
            .env("MOONTV_DATA_DIR", &dir)
            .env(
                "MOONTV_MEDIA_DIR",
                std::env::var_os("MOONTV_MEDIA_DIR")
                    .map(std::path::PathBuf::from)
                    .unwrap_or_else(|| {
                        std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("media")
                    }),
            )
            .current_dir(&dir)
            .output()
            .unwrap();
        fs::remove_dir_all(dir).unwrap();
        assert!(
            result.status.success(),
            "{}\n{}",
            String::from_utf8_lossy(&result.stdout),
            String::from_utf8_lossy(&result.stderr)
        );
        return;
    }
    moontv_native::media_server::start().expect("isolated demo media server");
    let mut app = Headless::start(EngineConfig::new(Root::of::<moontv_native::App>())).unwrap();
    app.set_viewport(size(px(1260.), px(820.))).unwrap();
    app.first_render().unwrap();
    app.wait_for("MoonTVPlus").unwrap();
    if let Ok(base) = std::env::var("MOONTV_CONTRACT_BASE") {
        assert_eq!(
            url::Url::parse(&base).unwrap().host_str(),
            Some("127.0.0.1")
        );
        let guest = option_env!("MOONTV_DESKTOP_GUEST_BASE") == Some(base.as_str());
        let user = std::env::var("MOONTV_CONTRACT_USER").unwrap();
        let password = std::env::var("MOONTV_CONTRACT_PASS").unwrap();
        if guest {
            app.press("连接状态").unwrap();
            app.wait_for("登录 MoonTVPlus").unwrap();
            app.press_key("Escape").unwrap();
            app.wait_for_gone("返回浏览", std::time::Duration::from_secs(5))
                .unwrap();
            app.set_viewport(size(px(1100.), px(700.))).unwrap();
            app.press("外观").unwrap();
            app.press("浅色").unwrap();
            let title = "id:work-card-回声档案-2026";
            app.type_text("id:global-search", "回声档案").unwrap();
            app.submit("id:global-search").unwrap();
            app.wait_for_within(title, std::time::Duration::from_secs(25))
                .unwrap();
            app.press(title).unwrap();
            app.wait_for("id:detail-episode-2").unwrap();
            app.press("id:detail-episode-2").unwrap();
            app.wait_for("返回浏览").unwrap();
            app.press("返回浏览").unwrap();
            app.wait_for("id:detail-episode-2").unwrap();
            app.press("id:detail-episode-2").unwrap();
            app.wait_for("返回浏览").unwrap();
            let field = "id:field-本站密码";
            app.type_text("id:guest-account", &user).unwrap();
            app.type_text(field, "fixture-invalid-password").unwrap();
            app.submit(field).unwrap();
            app.wait_for_within("用户名或密码错误", std::time::Duration::from_secs(15))
                .unwrap();
            app.clear(field).unwrap();
            app.type_text(field, &password).unwrap();
            app.submit(field).unwrap();
            app.wait_for_within("id:video-stage", std::time::Duration::from_secs(30))
                .unwrap();
            return;
        }
        app.press("设置 >> nth=0").unwrap();
        app.press("退出演示").unwrap();
        for (field, value) in [
            ("实例地址", base.as_str()),
            ("用户名", user.as_str()),
            ("密码", password.as_str()),
        ] {
            let selector = format!("id:field-{field}");
            app.clear(&selector).unwrap();
            app.type_text(&selector, value).unwrap();
        }
        app.press("连接并登录").unwrap();
        app.wait_for_within("热门电影", std::time::Duration::from_secs(25))
            .unwrap();
        for (width, height, theme) in [(1260., 820., "浅色"), (1100., 700., "深色")] {
            app.set_viewport(size(px(width), px(height))).unwrap();
            app.press("外观").unwrap();
            app.press(theme).unwrap();
            app.wait_for_within("id:nav-tv", std::time::Duration::from_secs(25))
                .unwrap();
            app.press("id:nav-tv").unwrap();
            app.wait_for("暮色电台").unwrap();
            app.press("id:nav-following").unwrap();
            app.wait_for("按最近观看排序").unwrap();
            for (link, proof) in [
                ("账号安全与通知", "管理当前实例的账号"),
                ("电视遥控与订阅", "复制 OrionTV 实例地址"),
                ("实例管理", "当前实例与账号"),
                (
                    "观影室",
                    "使用当前实例的房间服务。加入房间后可单独选择是否跟播。",
                ),
                ("实例下载", "实例下载"),
                ("站内通知", "站内通知"),
            ] {
                app.press("设置 >> nth=0").unwrap();
                app.wait_for(link).unwrap();
                app.press(link).unwrap();
                app.wait_for(proof)
                    .unwrap_or_else(|err| panic!("route {link}: {err}"));
                if link == "账号安全与通知" {
                    app.wait_for("关闭 Telegram 通知").unwrap();
                    app.press("关闭 Telegram 通知").unwrap();
                    app.wait_for("开启 Telegram 通知").unwrap();
                    app.press("开启 Telegram 通知").unwrap();
                    app.wait_for("关闭 Telegram 通知").unwrap();
                    app.press("解除绑定").unwrap();
                    app.wait_for("确认解除本人绑定").unwrap();
                    app.press("取消").unwrap();
                    app.wait_for("解除绑定").unwrap();
                    let alias = if theme == "浅色" {
                        "添加设备备注"
                    } else {
                        "备注 · 工作室"
                    };
                    app.wait_for(alias).unwrap();
                    app.press(&format!("{alias} >> nth=0")).unwrap();
                    app.clear("id:field-设备备注").unwrap();
                    app.type_text("id:field-设备备注", "工作室").unwrap();
                    app.press("保存备注").unwrap();
                    app.wait_for("备注 · 工作室").unwrap();
                }
            }
            app.press("首页").unwrap();
            app.clear("id:global-search").unwrap();
            app.type_text("id:global-search", "回声档案").unwrap();
            app.press_key("Escape").unwrap();
            app.submit("id:global-search").unwrap();
            let result = "id:work-card-回声档案-2026";
            app.wait_for_within(result, std::time::Duration::from_secs(20))
                .unwrap();
            app.press(result).unwrap();
            app.wait_for("详情 · 选集").unwrap();
            app.wait_for("id:detail-episode-2").unwrap();
            app.press("id:detail-episode-2").unwrap();
            app.wait_for("id:video-stage").unwrap();
            app.press("清晰度").unwrap();
            app.wait_for("关闭清晰度菜单").unwrap();
            app.press_key("Escape").unwrap();
            app.press("倍速").unwrap();
            app.wait_for("关闭倍速菜单").unwrap();
            app.press_key("Escape").unwrap();
            app.press("返回").unwrap();
            app.wait_for("详情 · 选集").unwrap();
        }

        return;
    }
    for (width, height, theme) in [(1260., 820., "浅色"), (1100., 700., "深色")] {
        app.set_viewport(size(px(width), px(height))).unwrap();
        app.press("外观").unwrap();
        app.wait_for(theme).unwrap();
        app.press(theme).unwrap();
        app.press("我的收藏").unwrap();
        app.wait_for("演示资料的本机片单；不会与账号数据混在一起")
            .unwrap();
        app.press("id:nav-following").unwrap();
        app.wait_for("按最近观看排序").unwrap();
        app.press("id:nav-history").unwrap();
        app.wait_for("演示资料的本机记录；账号资料与演示资料分开保存")
            .unwrap();
        app.press("单源浏览").unwrap();
        app.wait_for("演示模式没有单源浏览").unwrap();
        app.press("短剧").unwrap();
        app.wait_for("演示模式没有短剧片源").unwrap();
        app.press("设置 >> nth=0").unwrap();
        app.wait_for("实例与账号").unwrap();
        app.press("大屏模式").unwrap();
        app.wait_for("退出大屏").unwrap();
        app.press("个人中心").unwrap();
        app.wait_for("实例与账号").unwrap();
        app.press("退出大屏").unwrap();
        app.press("首页").unwrap();
        app.clear("id:global-search").unwrap();
        app.type_text("id:global-search", "回声档案").unwrap();
        app.wait_for("搜索建议").unwrap();
        app.press_key("Escape").unwrap();
        assert!(!app.screen().texts().contains(&"搜索建议"));
        app.submit("id:global-search").unwrap();
        app.wait_for("演示片单在本机即时筛选；真实实例会聚合所有已启用片源")
            .unwrap();
        app.wait_for("回声档案").unwrap();
        app.press("回声档案 >> nth=0").unwrap();
        app.wait_for("详情 · 选集").unwrap();
        app.press("id:detail-episode-2").unwrap();
        app.wait_for("id:video-stage").unwrap();
        app.press("倍速").unwrap();
        app.wait_for("关闭倍速菜单").unwrap();
        app.press_key("Escape").unwrap();
        app.press("倍速").unwrap();
        app.wait_for("关闭倍速菜单").unwrap();
        app.press("倍速").unwrap();
        app.press("返回").unwrap();
        app.wait_for("详情 · 选集").unwrap();
        app.press("首页").unwrap();
    }
}
