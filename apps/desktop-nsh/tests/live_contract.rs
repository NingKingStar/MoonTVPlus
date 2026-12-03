//! Live contract test: drives this client's real API code (`src/api.rs`)
//! against an isolated instance started by
//! `tests/contract/isolated-run.mjs`.
//!
//! It is skipped unless `MOONTV_CONTRACT_BASE` is set, so `cargo test` stays
//! offline and green without a server. Nothing here writes to a shared
//! database: the runner creates a throwaway SQLite file and a loopback server.

use moontv_native::api;
use moontv_native::api_transport::{self, ApiError};
use moontv_native::model::{FavoriteEntry, ProgressEntry, group_results};

fn env(key: &str) -> Option<String> {
    std::env::var(key).ok().filter(|v| !v.trim().is_empty())
}

fn require(key: &str) -> String {
    env(key).unwrap_or_else(|| panic!("{key} must be set for the live contract test"))
}

/// Returns the token metadata with one field replaced, keeping the rest.
fn stale_token(token: &str, patch: impl Fn(&mut serde_json::Value)) -> String {
    let mut value = api_transport::token_metadata(token).expect("login token is JSON metadata");
    patch(&mut value);
    moontv_native::model::encode_query(&value.to_string())
}

#[test]
fn live_contract() {
    let Some(base) = env("MOONTV_CONTRACT_BASE") else {
        println!("live contract skipped: MOONTV_CONTRACT_BASE is not set");
        return;
    };
    let user = require("MOONTV_CONTRACT_USER");
    assert_eq!(
        url::Url::parse(&base).unwrap().host_str(),
        Some("127.0.0.1")
    );
    let pass = require("MOONTV_CONTRACT_PASS");

    let runtime = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .expect("tokio runtime");

    runtime.block_on(async move {
        // --- instance ---------------------------------------------------
        let config = api::server_config(&base).await.expect("server-config");
        assert_eq!(
            config["StorageType"].as_str(),
            Some("d1"),
            "isolated instance must report its storage type"
        );
        assert_eq!(config["LoginRequireTurnstile"].as_bool(), Some(false));

        // --- login ------------------------------------------------------
        let wrong = api::login(&base, &user, "definitely-wrong").await;
        assert!(
            matches!(wrong, Err(ApiError::Unauthorized)),
            "wrong password must map to Unauthorized, got {:?}",
            wrong.err()
        );

        let login = api::login(&base, &user, &pass).await.expect("login");
        assert_eq!(login.username, user);
        assert!(api_transport::sync_supported(), "d1 storage supports sync");

        let token = login.token.clone();
        use moontv_native::tv;
        assert!(tv::devices(&base,&token).await.expect("TV discovery").is_empty());
        assert!(tv::command(&base,&token,"nonexistent-fixture-tv",false,serde_json::json!({"key":"ok"})).await.is_err());
        {
            let mut receiver=tv::TelevisionReceiver::register(&base,&token).await.expect("genuine login registers receiver");
            let devices=tv::devices(&base,&token).await.unwrap();
            assert!(devices.iter().any(|d|d.device_id==receiver.id()));
            for (event,cmd) in [
                ("key",serde_json::json!({"key":"down"})),("key",serde_json::json!({"key":"digit","digit":"3"})),
                ("text",serde_json::json!({"mode":"replace","text":"片名"})),("text",serde_json::json!({"mode":"append","text":"二"})),
                ("text",serde_json::json!({"mode":"backspace"})),("text",serde_json::json!({"mode":"clear"}))] {
                tv::command(&base,&token,receiver.id(),event=="text",cmd.clone()).await.expect("relay command");
                let (name,value)=tokio::time::timeout(std::time::Duration::from_secs(5),receiver.events.recv()).await.unwrap().unwrap();
                assert_eq!(name,format!("tv-remote:{event}")); assert_eq!(value,cmd);
            }
        }
        let old = tv::personal_subscription(&base,&token,false,true,false).await.expect("personal TVBox");
        assert!(old.contains("adFilter=true"));
        let new = tv::personal_subscription(&base,&token,true,false,true).await.expect("reset personal TVBox");
        assert!(new.contains("yellowFilter=true"));
        let invalidated = ureq::get(&old).call();
        assert!(matches!(invalidated,Err(ureq::Error::Status(401,_))), "old subscription must stop working");
        assert!(ureq::get(&new).call().is_ok(),"new subscription must work");

        use moontv_native::account::{create_challenge,poll_challenge,cancel_challenge,LoginStatus};
        let qr = create_challenge(&base,false).await.expect("create test QR");
        assert!(matches!(poll_challenge(&base,&qr).await.unwrap(),LoginStatus::Waiting(false)));
        let image_url=moontv_native::model::api_url(&base,&format!("api/auth/qr/image?data={}",moontv_native::model::encode_query(&qr.link)));
        assert!(ureq::get(&image_url).call().unwrap().into_string().unwrap().contains("<svg"));
        let confirm=moontv_native::model::api_url(&base,"api/auth/qr/confirm");
        ureq::post(&confirm).set("Cookie",&format!("auth={token}")).set("Content-Type","application/json").send_string(&serde_json::json!({"token":qr.token}).to_string()).expect("confirm from isolated signed-in device");
        let LoginStatus::Confirmed(approved)=poll_challenge(&base,&qr).await.expect("read one-time cookie") else {panic!("QR confirmation missing")};
        assert_eq!(approved.username,user);
        assert!(api_transport::token_metadata(&approved.token).is_some());
        assert!(matches!(poll_challenge(&base,&qr).await.unwrap(),LoginStatus::Ended));
        let cancelled=create_challenge(&base,false).await.unwrap();
        cancel_challenge(&base,&cancelled).await.unwrap();
        assert!(matches!(poll_challenge(&base,&cancelled).await.unwrap(),LoginStatus::Ended));
        assert!(login.chat.home && login.chat.details && login.chat.player);
        use moontv_native::ai_chat::{self,Event,Message};
        let mut chat=ai_chat::open(&base,&token,"测试时间",None,&[]).unwrap();
        let mut answer=Message::default();
        let mut ended=false;
        while let Some(event)=chat.recv().await {
            match event {Event::Done=>{ended=true;break},Event::Failure(e)=>panic!("fixture chat failed: {e}"),e=>ai_chat::apply(&mut answer,e)}
        }
        assert!(ended);
        assert_eq!(answer.content,"本机问片完成");
        assert!(answer.tool_calls.iter().any(|t|t.name=="get_current_time" && t.ok==Some(true)));
        use moontv_native::admin;
        use moontv_native::admin_catalog::{self as catalog,Kind};
        for (kind, mut draft) in [
            (Kind::Category,serde_json::json!({"name":"隔离分类","query":"fixture-cat","type":"movie"})),
            (Kind::Room,serde_json::json!({"name":"隔离直播间","platform":"huya","roomId":"fixture-test"})),
            (Kind::Source,serde_json::json!({"name":"隔离片源","key":"fixture-new","api":base,"detail":""})),
        ]{
            let before=catalog::list(&base,&token,kind).await.unwrap();
            catalog::change(&base,&token,kind,&before,None,"add",&draft).await.expect("add isolated directory row");
            let rows=catalog::list(&base,&token,kind).await.unwrap();
            let i=rows.iter().position(|r|r["name"]==draft["name"]).unwrap();
            catalog::change(&base,&token,kind,&rows,Some(i),"disable",&draft).await.unwrap();
            assert!(catalog::change(&base,&token,kind,&rows,Some(i),"delete",&draft).await.is_err(),"reject stale row");
            let mut rows=catalog::list(&base,&token,kind).await.unwrap();
            assert_eq!(rows[i]["disabled"],true);
            if kind!=Kind::Category{
                draft["name"]=serde_json::json!("隔离更新");
                catalog::change(&base,&token,kind,&rows,Some(i),"edit",&draft).await.unwrap();
                rows=catalog::list(&base,&token,kind).await.unwrap();
                assert_eq!(rows[i]["name"],draft["name"]);
            }
            if kind==Kind::Source{
                for (op,property,expected) in [
                    ("update_weight","weight",serde_json::json!(78)),
                    ("toggle_special_source","nativeSpecial",serde_json::json!(true)),
                    ("toggle_client_ad","nativeClientAd",serde_json::json!(true)),
                ]{
                    catalog::change(&base,&token,kind,&rows,Some(i),op,&serde_json::json!({"weight":78})).await.unwrap();
                    rows=catalog::list(&base,&token,kind).await.unwrap();
                    assert_eq!(rows[i][property],expected);
                }
            }
            let idx=if i>0{
                catalog::change(&base,&token,kind,&rows,Some(i),"up",&draft).await.unwrap();
                rows=catalog::list(&base,&token,kind).await.unwrap();
                assert_eq!(rows[i-1]["name"],draft["name"]);i-1
            }else{i};
            catalog::change(&base,&token,kind,&rows,Some(idx),"delete",&draft).await.unwrap();
            assert_eq!(catalog::list(&base,&token,kind).await.unwrap().len(),before.len());
        }
        verify_script_registry(&base,&token).await;
        {
            let k=Kind::Source;
            let rows=catalog::list(&base,&token,k).await.unwrap();
            let i=rows.iter().position(|s|s["key"]=="fixture-c").unwrap();
            catalog::change(&base,&token,k,&rows,Some(i),"toggle_special_source",&serde_json::json!({})).await.unwrap();
            let normal=api::source_sites(&base,&token).await.unwrap();
            let special=api::source_sites_scoped(&base,&token,true).await.unwrap();
            assert!(normal.iter().all(|s|s.key!="fixture-c") && special.iter().any(|s|s.key=="fixture-c"));
            let regular=api::search(&base,&token,"回声档案").await.unwrap();
            let results=api::search_scoped(&base,&token,"回声档案",true).await.unwrap();
            assert!(regular.iter().all(|c|c.source!="fixture-c"));
            let c=results.iter().find(|c|c.source=="fixture-c").unwrap();
            assert!(c.special && api::detail(&base,&token,&c.source,&c.id,Some(c)).await.unwrap().special);
            assert!(api::detail(&base,&token,&c.source,&c.id,None).await.is_err());
            let rows=catalog::list(&base,&token,k).await.unwrap();
            catalog::change(&base,&token,k,&rows,Some(i),"toggle_special_source",&serde_json::json!({})).await.unwrap();
        }
        let overview=admin::overview(&base,&token).await.expect("owner overview");
        assert_eq!(overview.role,"owner");
        let group=admin::display_group(&base,&token,"AIConfig").await.unwrap();
        let model=admin::fields().iter().find(|f|f.group=="AIConfig" && f.key=="OpenAIModel").unwrap();
        assert!(!group["OpenAIApiKey"].value.contains("fixture"));
        admin::set_field(&base,&token,model,"fixture-revised",&group["OpenAIModel"].fingerprint).await.expect("update isolated model and reread");
        let changed=admin::display_group(&base,&token,"AIConfig").await.unwrap();
        assert_eq!(changed["OpenAIApiKey"].fingerprint,group["OpenAIApiKey"].fingerprint);
        assert!(admin::set_field(&base,&token,model,"stale",&group["OpenAIModel"].fingerprint).await.is_err());
        admin::set_field(&base,&token,model,&group["OpenAIModel"].value,&changed["OpenAIModel"].fingerprint).await.unwrap();
        let scoped="native-admin-fixture";
        admin::user_action(&base,&token,"add",scoped,"fixture-account-only").await.unwrap();
        assert_eq!(admin::users(&base,&token,1,scoped).await.unwrap().total,1);
        verify_group_access(&base,&token,scoped).await;
        admin::user_action(&base,&token,"ban",scoped,"").await.unwrap();
        assert!(admin::users(&base,&token,1,scoped).await.unwrap().users[0].banned);
        admin::user_action(&base,&token,"unban",scoped,"").await.unwrap();
        admin::user_action(&base,&token,"deleteUser",scoped,"").await.unwrap();
        assert!(admin::users(&base,&token,1,scoped).await.unwrap().users.is_empty());
        use moontv_native::server_download;
        let media_base = require("MOONTV_CONTRACT_FIXTURE_MEDIA");
        {
            // A second, controlled instance with the legacy mobile resource routes.
            // Only the fixture's own dummy credential may reach this port.
            let adapter=format!("{}/",media_base.trim_end_matches('/'));
            let key="isolated-acg-adapter";
            api_transport::install(&adapter,key,"localstorage");
            for provider in 0..4 {
                let page=moontv_native::acg::search(&adapter,key,provider,"本机原创样片",1).await.unwrap();
                assert_eq!(page.rows.len(),1);assert_eq!(page.rows[0].title,"本机原创样片");
                assert!(moontv_native::acg::public_link(&page.rows[0].torrent_url,true).is_some());
                assert_eq!(page.more,provider==0);
            }
            let last=moontv_native::acg::search(&adapter,key,0,"本机原创样片",2).await.unwrap();
            assert!(last.rows.is_empty() && !last.more);
            let missing=format!("{adapter}without-adapter/");
            api_transport::install(&missing,key,"localstorage");
            assert!(matches!(moontv_native::acg::search(&missing,key,0,"本机原创样片",1).await,Err(ApiError::Http(404))));
            api_transport::install(&base,&token,&login.storage);
        }
        {
            use moontv_native::catalog_channels::{Channels,movies};
            let mut channels=Channels::default();
            for key in ["doubanDataSource", "doubanDataSourceBackup"] {channels.set(key,"custom").unwrap();}
            channels.set("doubanProxyUrl",&format!("{media_base}/catalog-unavailable?url=")).unwrap();
            channels.set("doubanProxyUrlBackup",&format!("{media_base}/catalog-backup?url=")).unwrap();
            let query=moontv_native::discover::Query::Categories {kind:"movie",category:"热门".into(), type_:"全部".into(),start:12,limit:12};
            let rows=movies(&base,&token,&query,&channels).await.expect("fallback to a distinct custom proxy with no account credentials");
            assert_eq!(rows.len(),1);
            assert_eq!(rows[0].id,"fixture-catalog");
            assert_eq!(rows[0].title,"备用渠道作品");
        }
        use moontv_native::offline;
        assert!(require("MOONTV_DATA_DIR").contains("moontv-nsh-contract-"));
        let dir_user="offline-fixture";
        let data=std::path::PathBuf::from(require("MOONTV_DATA_DIR"));
        let export_dir=data.parent().unwrap().join("offline-exports");
        std::fs::create_dir(&export_dir).unwrap();
        assert!(offline::export::choose_directory(dir_user,&data).is_err());
        offline::export::choose_directory(dir_user,&export_dir).unwrap();
        assert!(offline::export::chosen_directory("other-profile").is_none());
        verify_offline_resume(dir_user,&media_base).await;
        for (i,slug) in ["master.m3u8","range/index.m3u8","clip.mp4","enc-ts/index.m3u8","enc-fmp4/index.m3u8"].iter().enumerate(){
            let e=offline::Episode{source:"fixture-a".into(),id:"cache".into(),index:i,title:"离线样片".into(),..Default::default()};
            let origin=format!("{}/media/{slug}",media_base.trim_end_matches('/'));
            let automatic = i==2;
            let prefs = offline::Options {mode: if automatic {offline::Destination::Filesystem}else{offline::Destination::Indexeddb},
                segments:4,..Default::default()};
            if automatic {std::fs::write(export_dir.join("MoonTVPlus-离线样片-3.mp4"),b"existing export").unwrap();}
            offline::start_with(dir_user,e.clone(),Some(&origin),prefs).unwrap();
            let task=tokio::time::timeout(std::time::Duration::from_secs(30),async{loop{
                if let Some(t)=offline::tasks(dir_user).into_iter().find(|t|t.episode==e && matches!(t.phase.as_str(),"已完成"|"失败")){break t;}
                tokio::time::sleep(std::time::Duration::from_millis(50)).await;
            }}).await.unwrap();
            assert_eq!(task.phase,"已完成","{}",task.message);
            let (folder,entry)=offline::complete(dir_user,&e).unwrap();
            assert!(offline::complete("other-profile",&e).is_none());
            let ext=offline::export::extension(dir_user,&e).unwrap();
            let dest=std::path::PathBuf::from(require("MOONTV_DATA_DIR")).join(format!("fixture-{i}.{ext}"));
            offline::export::save(dir_user,&e,&dest).unwrap();
            let merged=std::fs::read(dest).unwrap();
            if automatic {
                let copy=export_dir.join("MoonTVPlus-离线样片-3 (1).mp4");
                tokio::time::timeout(std::time::Duration::from_secs(5),async{while !copy.exists(){
                    tokio::time::sleep(std::time::Duration::from_millis(20)).await;
                }}).await.unwrap();
                assert_eq!(std::fs::read(copy).unwrap(),merged);
                assert_eq!(std::fs::read(export_dir.join("MoonTVPlus-离线样片-3.mp4")).unwrap(),b"existing export");
            }
            if ext=="ts"{assert_eq!(merged[0],0x47);assert_eq!(merged[188],0x47);}else{assert_eq!(&merged[4..8],b"ftyp");}
            let link=offline::playback(dir_user,&e).unwrap();
            let response=ureq::get(&link).set("Range","bytes=0-15").call().unwrap();
            assert_eq!(response.status(),206);
            if i<2{
                let listing=std::fs::read_to_string(folder.join(entry)).unwrap();
                assert!(listing.starts_with("#EXTM3U") && !listing.contains("http"));
                let seg=task.sizes.keys().find(|n|n.ends_with(".m4s") || n.ends_with(".ts")).unwrap();
                std::fs::remove_file(folder.join(seg)).unwrap();
                assert!(offline::complete(dir_user,&e).is_none());
            }
            offline::reset();
            assert!(ureq::get(&link).call().is_err());
            offline::remove(dir_user,&e).unwrap();
        }
        let hls = format!("{}/media/ts/index.m3u8",media_base.trim_end_matches('/'));
        server_download::create(&base,&token,"fixture-a","stored",0,"测试下载",&hls).await.expect("submit isolated download");
        let completed=tokio::time::timeout(std::time::Duration::from_secs(45),async{
            loop {
                let tasks=server_download::tasks(&base,&token).await.unwrap();
                let row=tasks.iter().find(|t|t.video_id=="stored").unwrap();
                assert_ne!(row.status,"error","download failed: {:?}",row.error_message);
                if row.status=="completed"{break row.clone();}
                tokio::time::sleep(std::time::Duration::from_millis(250)).await;
            }
        }).await.expect("download must complete");
        let playlist=server_download::playlist(&base,&completed.source,&completed.video_id,0).unwrap();
        let content=api_transport::send(api_transport::request(playlist.clone(),&token),15).await.unwrap();
        assert!(content.text().contains("#EXTM3U"));
        use moontv_native::relay;
        relay::start().expect("bind loopback relay");
        relay::configure(&base, &token);
        let master=format!("{}/media/master.m3u8",std::env::var("MOONTV_CONTRACT_FIXTURE_MEDIA").unwrap().trim_end_matches('/'));
        let sample=moontv_native::source_speed::sample(master,false,4000).await.expect("bounded HLS throughput");
        assert!(sample.kbps>0.0);
        let script_media=format!("{}/header-media/index.m3u8",std::env::var("MOONTV_CONTRACT_FIXTURE_MEDIA").unwrap().trim_end_matches('/'));
        let headers=std::collections::BTreeMap::from([("X-Fixture-Media".to_string(),"scoped-only".to_string())]);
        let signed=relay::script_url(&script_media,&headers).unwrap();
        let child_manifest=ureq::get(&signed).call().expect("source headers with no instance token").into_string().unwrap();
        let child=child_manifest.lines().find(|l|l.starts_with("http")).unwrap();
        assert_eq!(ureq::get(child).call().unwrap().into_string().unwrap(),"fixture scoped segment");
        let hits=||ureq::get(&script_media.replace("index.m3u8","hits")).set("X-Fixture-Media","scoped-only").call().unwrap().into_string().unwrap().parse::<u32>().unwrap();
        let before=hits();
        assert_eq!(relay::prepare(&signed,2,&Default::default()),Some(1));
        assert_eq!(relay::claim(&signed),Some(signed.clone()));
        assert_eq!(hits(),before+1);
        let part=ureq::get(child).set("Range","bytes=0-6").call().unwrap();
        assert_eq!(part.status(),206);
        assert_eq!(part.into_string().unwrap(),"fixture");
        assert_eq!(hits(),before+1,"playback consumed the prepared bytes");
        let handoff=relay::external_url(&signed).expect("same scoped headers on timed external handoff");
        assert!(ureq::get(&handoff).call().is_ok());
        let wrong=child.replace("&s=", "&s=x");
        assert!(matches!(ureq::get(&wrong).call(),Err(ureq::Error::Status(403,_))));
        let native = relay::url(&playlist).expect("session media URL");
        let external = relay::external_url(&native).expect("bounded external access");
        let manifest = ureq::get(&external).call().expect("open exported playlist")
            .into_string().unwrap();
        let segment = manifest.lines().find(|line| !line.is_empty() && !line.starts_with('#'))
            .expect("playlist must have an actual media segment");
        assert_eq!(ureq::get(segment).call().expect("open child media").status(), 200);
        relay::clear();
        assert!(matches!(ureq::get(segment).call(), Err(ureq::Error::Status(403, _))));
        server_download::change(&base,&token,&completed.id,true).await.expect("delete isolated download");
        use moontv_native::danmaku;
        let shows = danmaku::search(&base,&token,"回声").await.unwrap();
        let eps = danmaku::episodes(&base,&token,shows[0].id).await.unwrap();
        assert_eq!(danmaku::matched(&base,&token,"回声 第二集").await.unwrap(),eps);
        let timed = danmaku::comments(&base,&token,eps[0].id).await.unwrap();
        assert_eq!(timed[0].at,2.5);
        assert_eq!(timed[0].message,"第二幕");
        let rules = [danmaku::Rule{keyword:"第.幕".into(),kind:"regex".into(),enabled:true,id:None}];
        danmaku::save_rules(&base,&token,&rules).await.unwrap();
        let read_rules=danmaku::rules(&base,&token).await.unwrap();
        assert_eq!(read_rules,rules);
        assert!(danmaku::compile_rules(&read_rules).unwrap().is_match(&timed[0].message));
        let rooms=moontv_native::live::rooms(&base,&token).await.expect("read authorized rooms");
        assert_eq!(rooms[0].name,"本地直播间");
        assert!(moontv_native::live::media(&base,&token,&Default::default(),&rooms[0]).await.is_err());
        let stations = moontv_native::live::sources(&base, &token).await.expect("read M3U sources");
        let station = stations.iter().find(|s| s.key == "fixture-live").unwrap();
        let channels = moontv_native::live::channels(&base,&token,&station.key).await.expect("fetch and parse local M3U");
        let channel = channels.iter().find(|c| c.tvg_id == "fixture-tv").unwrap();
        assert_eq!(channel.name,"本地频道");
        let stream = moontv_native::live::media(&base,&token,station,channel).await.expect("precheck live manifest");
        assert!(stream.starts_with(&base) && stream.contains("api/proxy/m3u8"));
        let epg = moontv_native::live::programs(&base,&token,&station.key,&channel.tvg_id).await.expect("XMLTV fixture EPG");
        let guide=moontv_native::live::guide_text(&epg,api_transport::now_ms() as i64/1000);
        assert!(guide.contains("午间回声") && guide.contains("下个节目") && guide.contains("正在播出") && guide.contains("接下来"),"{}",guide);
        let notifications = api::notifications(&base, &token).await.expect("read isolated inbox");
        assert_eq!(notifications.iter().filter(|n|!n.read).count(),2);
        assert_eq!(api::unread_favorite_updates(&notifications).get("fixture-a+1001"),Some(&2));
        let notice=notifications.iter().find(|n|n.id=="fixture-release").unwrap();
        assert_eq!(notice.updated_work().unwrap().candidates[0].key(),"fixture-a+1001");
        api::change_notification(&base,&token,api::NotificationAction::Read(notice.id.clone())).await.unwrap();
        assert_eq!(api::notifications(&base,&token).await.unwrap().iter().filter(|n|!n.read).count(),1);
        api::change_notification(&base,&token,api::NotificationAction::Delete(notice.id.clone())).await.unwrap();
        assert_eq!(api::notifications(&base,&token).await.unwrap()[0].id,"fixture-info");
        api::change_notification(&base, &token, api::NotificationAction::Clear).await.expect("clear isolated inbox");
        let _ = moontv_native::account::email_settings(&base,&token).await.expect("read email preference");
        let _ = moontv_native::account::devices(&base,&token).await.expect("list sessions");
        let metadata = api_transport::token_metadata(&token).expect("token metadata");
        let access_ms = metadata["timestamp"].as_u64().expect("timestamp");
        let refresh_ms = metadata["refreshExpires"].as_u64().expect("refreshExpires");
        let sixty_days = 60 * 24 * 60 * 60 * 1000;
        let age = refresh_ms.saturating_sub(access_ms);
        assert!(
            age.abs_diff(sixty_days) < 5 * 60 * 1000,
            "refresh window should be 60 days, got {age} ms"
        );

        // --- search -----------------------------------------------------
        let results = api::search(&base, &token, "回声").await.expect("search");
        assert!(
            results.len() >= 4,
            "expected both fixture sources, got {results:?}"
        );
        let current = results
            .iter()
            .find(|c| c.source == "fixture-a" && c.id == "1001")
            .expect("fixture-a/1001 in results");
        assert_eq!(current.title, "回声档案");
        assert_eq!(current.year, "2026");
        assert_eq!(current.source_name, "夹具 A");
        assert_eq!(current.kind, "科幻");
        assert_eq!(current.episodes.len(), 2, "two .m3u8 episodes");
        assert_eq!(current.episode_titles.len(), 2);
        assert!(current.episodes.iter().all(|e| e.ends_with(".m3u8")));
        assert!(
            current.desc.contains("录音"),
            "html tags stripped: {}",
            current.desc
        );
        assert!(!current.desc.contains("<p>"));

        let mirror = results
            .iter()
            .find(|c| c.source == "fixture-c" && c.id == "2001")
            .expect("fixture-c mirror in results");
        assert_eq!(mirror.title, "回声档案");
        assert_eq!(mirror.year, "2026");
        assert_eq!(mirror.source_name, "夹具 C（慢）");
        assert_eq!(mirror.episodes.len(), 2);

        let works = group_results(results.clone());
        let years: Vec<&str> = works
            .iter()
            .filter(|w| w.title == "回声档案")
            .map(|w| w.year.as_str())
            .collect();
        assert!(years.contains(&"2026") && years.contains(&"2020"));
        assert_ne!(
            works.iter().filter(|w| w.title == "回声档案").count(),
            1,
            "same title in two years must not be merged"
        );
        let echo = works
            .iter()
            .find(|w| w.title == "回声档案" && w.year == "2026")
            .expect("2026 work");
        assert_eq!(echo.candidates.len(), 2, "two sources for one work");
        let backup = moontv_native::model::next_backup_candidate(
            echo,
            "fixture-a",
            &["fixture-a".to_string()],
        )
        .expect("a backup source");
        assert_eq!(backup.source, "fixture-c");
        assert_eq!(
            moontv_native::model::preferred_source(echo, Some("fixture-c"), None),
            Some("fixture-c".to_string())
        );
        assert_eq!(
            moontv_native::model::preferred_source(echo, Some("gone"), None),
            Some(echo.candidates[0].source.clone())
        );

        // --- incremental SSE search --------------------------------------
        let started = std::time::Instant::now();
        // A different query from the JSON search above: the instance caches
        // per-query results, and this test needs the slow source to be slow.
        let mut stream =
            moontv_native::search_stream::open(&base, &token, "暮色").expect("search stream");
        let mut first_source_at = None;
        let mut complete_at = None;
        let mut streamed = 0_usize;
        let mut completions = (0_usize, 0_usize);
        let mut order: Vec<String> = Vec::new();
        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(40);
        loop {
            let remaining = deadline.saturating_duration_since(std::time::Instant::now());
            if remaining.is_zero() {
                panic!("stream did not complete; events={order:?}");
            }
            let event = tokio::time::timeout(remaining, stream.next())
                .await
                .expect("stream idle timeout");
            let Some(event) = event else { break };
            match event {
                moontv_native::search_stream::Event::Start { total_sources } => {
                    assert_eq!(total_sources, 3, "three configured sources");
                    order.push("start".into());
                }
                moontv_native::search_stream::Event::SourceResults {
                    source,
                    results,
                    ..
                } => {
                    if source == "fixture-a" {
                        first_source_at = Some(started.elapsed());
                        assert_eq!(results.len(), 3, "catalog from fixture A");
                        streamed += results.len();
                    }
                    order.push(format!("source:{source}"));
                }
                moontv_native::search_stream::Event::SourceError { source, .. } => {
                    order.push(format!("error:{source}"));
                }
                moontv_native::search_stream::Event::Complete {
                    total_results,
                    completed_sources,
                } => {
                    complete_at = Some(started.elapsed());
                    completions = (total_results, completed_sources);
                    order.push("complete".into());
                    break;
                }
                moontv_native::search_stream::Event::Failed { error } => {
                    panic!("stream failed: {:?}", error.message())
                }
            }
        }
        assert_eq!(streamed, 3, "fixture A returned its three usable items");
        assert_eq!(
            completions,
            (4, 3),
            "two sources returned four results in total"
        );
        let first_at = first_source_at.expect("a source result arrived");
        let complete_at = complete_at.expect("complete arrived");
        assert!(
            complete_at - first_at >= std::time::Duration::from_millis(900),
            "the fast source must be delivered before the slow one completes: first={first_at:?} complete={complete_at:?} order={order:?}"
        );
        assert!(
            order.iter().position(|item| item == "source:fixture-a")
                < order.iter().position(|item| item == "complete"),
            "source_result precedes complete: {order:?}"
        );

        // --- suggestions -------------------------------------------------
        let hints = api::suggestions(&base, &token, "回")
            .await
            .expect("suggestions");
        assert!(
            hints.iter().any(|hint| hint == "回声档案"),
            "suggestions come from the first source's titles: {hints:?}"
        );

        // --- search history CRUD -----------------------------------------
        let initial = api::search_history(&base, &token)
            .await
            .expect("empty history");
        assert!(initial.is_empty());
        let after_one = api::add_search_history(&base, &token, "回声")
            .await
            .expect("add history");
        assert_eq!(after_one.first().map(String::as_str), Some("回声"));
        let after_two = api::add_search_history(&base, &token, "暮色")
            .await
            .expect("add second history");
        assert_eq!(after_two.first().map(String::as_str), Some("暮色"));
        assert!(after_two.iter().any(|item| item == "回声"));
        api::delete_search_history(&base, &token, Some("回声"))
            .await
            .expect("delete one keyword");
        let after_delete = api::search_history(&base, &token)
            .await
            .expect("history after delete");
        assert!(!after_delete.iter().any(|item| item == "回声"));
        assert!(after_delete.iter().any(|item| item == "暮色"));
        api::delete_search_history(&base, &token, None)
            .await
            .expect("clear history");
        assert!(
            api::search_history(&base, &token)
                .await
                .expect("cleared history")
                .is_empty()
        );

        // --- Bangumi calendar (fixture base URL configured by the runner) -
        let days = api::bangumi_calendar(&base, &token)
            .await
            .expect("bangumi calendar");
        assert_eq!(days.len(), 7, "a full week");
        let monday = days
            .iter()
            .find(|day| day.en == "monday")
            .expect("monday");
        assert_eq!(monday.cn, "星期一");
        assert_eq!(monday.items[0].title, "夹具番剧 1", "Chinese name first");
        assert_eq!(
            monday.items[1].title, "Original Only 1",
            "no Chinese name falls back to the original title"
        );
        assert!(
            monday.items[1].rate.is_empty(),
            "a zero score is not turned into a rating"
        );

        // --- source browsing (single source) -----------------------------
        let sites = api::source_sites(&base, &token)
            .await
            .expect("source sites");
        assert!(
            sites.iter().any(|site| site.key == "fixture-a"),
            "fixture A is available: {sites:?}"
        );
        assert_eq!(sites.len(), 3, "three enabled sources");
        let categories = api::source_categories(&base, &token, "fixture-a")
            .await
            .expect("source categories");
        assert!(
            categories.iter().any(|category| category.name == "电影"),
            "CMS classes reach the client: {categories:?}"
        );
        assert!(
            categories
                .iter()
                .any(|category| category.id == "81" && category.pid == "8"),
            "hierarchical children keep their parent"
        );
        let source_page = api::source_videos(&base, &token, "fixture-a", "1", 1)
            .await
            .expect("source videos page 1");
        assert_eq!(source_page.page_count, 2, "fixture pages hold two rows");
        assert_eq!(source_page.items.len(), 2);
        assert!(
            source_page.items.iter().all(|item| item.source == "fixture-a"
                && !item.episodes.is_empty()
                && item.episodes.iter().all(|episode| episode.ends_with(".m3u8"))),
            "source browse keeps the source identity and playable episodes"
        );
        let source_page2 = api::source_videos(&base, &token, "fixture-a", "1", 2)
            .await
            .expect("source videos page 2");
        assert_eq!(source_page2.page, 2);
        assert_eq!(source_page2.items.len(), 1);
        assert!(
            !source_page2.items.iter().any(|item| source_page
                .items
                .iter()
                .any(|first| first.id == item.id)),
            "the next page does not repeat page 1"
        );
        let source_hits = api::source_search(&base, &token, "fixture-a", "回声", 1)
            .await
            .expect("source search");
        assert_eq!(source_hits.items.len(), 2, "keyword matches two titles");
        assert!(
            source_hits
                .items
                .iter()
                .all(|item| item.title.contains("回声")),
            "the source-scoped search uses the source's own results"
        );
        let missing_source = api::source_categories(&base, &token, "nope").await;
        assert!(
            matches!(missing_source, Err(ApiError::BadResponse(ref message)) if message.contains("可用列表")),
            "an unavailable source is a precise error, got {missing_source:?}"
        );

        // --- short drama -------------------------------------------------
        let duanju_sites = api::duanju_sites(&base, &token)
            .await
            .expect("duanju sites");
        assert_eq!(duanju_sites.len(), 1, "only fixture A declares short drama");
        assert_eq!(duanju_sites[0].key, "fixture-a");
        assert_eq!(duanju_sites[0].type_id, "8");
        let duanju_categories = api::duanju_categories(&base, &token, "fixture-a")
            .await
            .expect("duanju categories");
        assert!(
            duanju_categories
                .iter()
                .any(|category| category.id == "8")
                && duanju_categories
                    .iter()
                    .any(|category| category.id == "81" && category.pid == "8"),
            "short drama keeps its parent and children: {duanju_categories:?}"
        );
        let duanju_page = api::duanju_videos(&base, &token, "fixture-a", "8", 1)
            .await
            .expect("duanju page 1");
        assert_eq!(duanju_page.page_count, 2);
        assert_eq!(duanju_page.items.len(), 2);
        assert!(
            duanju_page.items.iter().all(|item| !item.episodes.is_empty()),
            "short drama rows carry episodes for the detail page"
        );
        let duanju_page2 = api::duanju_videos(&base, &token, "fixture-a", "8", 2)
            .await
            .expect("duanju page 2");
        assert_eq!(duanju_page2.items.len(), 1);
        assert!(
            !duanju_page2.items.iter().any(|item| duanju_page
                .items
                .iter()
                .any(|first| first.id == item.id)),
            "short-drama pages do not repeat ids"
        );
        let recommends = api::duanju_recommends(&base, &token)
            .await
            .expect("duanju recommends");
        assert!(
            !recommends.is_empty()
                && recommends.iter().all(|item| !item.episodes.is_empty()),
            "recommendations are real rows with playable episodes: {recommends:?}"
        );

        // --- source detail ----------------------------------------------
        let detail = api::detail(&base, &token, "fixture-a", "1001", Some(current))
            .await
            .expect("source-detail");
        assert_eq!(
            detail.episodes.len(),
            detail.episode_headers.len(),
            "every episode carries its own header set"
        );
        assert!(
            detail.poster.starts_with("http"),
            "poster resolved: {}",
            detail.poster
        );
        let app_ua = api::media_url(&base, &detail, 0).expect("media url");
        assert!(
            app_ua.contains("/api/proxy-m3u8?url="),
            "the instance wraps configured sources for app user agents: {app_ua}"
        );

        // --- favorites --------------------------------------------------
        let before = api::favorites(&base, &token).await.expect("favorites");
        assert!(
            before.is_empty(),
            "fresh isolated database has no favorites"
        );

        let mut favorite = FavoriteEntry::from_candidate(&detail);
        favorite.saved_at = api_transport::now_ms();
        api::save_favorite(&base, &token, &favorite)
            .await
            .expect("save favorite");

        let saved = api::favorites(&base, &token).await.expect("favorites");
        let entry = saved
            .iter()
            .find(|f| f.key == favorite.key)
            .expect("saved entry");
        assert_eq!(entry.title, "回声档案");
        assert_eq!(entry.year, "2026");
        assert_eq!(entry.source_name, "夹具 A");
        assert_eq!(entry.total_episodes, 2);
        assert_eq!(entry.saved_at, favorite.saved_at);
        assert_eq!(
            entry.poster, favorite.poster,
            "cover comes back as a full URL"
        );
        assert_eq!(entry.synced, Some(true), "server copy is authoritative");
        assert_eq!(entry.wire["origin"], "vod");

        // --- play records ----------------------------------------------
        let mut progress = ProgressEntry {
            key: format!("{}+{}", detail.source, detail.id),
            source: detail.source.clone(),
            id: detail.id.clone(),
            title: detail.title.clone(),
            year: detail.year.clone(),
            poster: detail.poster.clone(),
            source_name: detail.source_name.clone(),
            episode_index: 1,
            episode_title: detail.episode_title(1),
            position: 37.5,
            duration: 1201.5,
            total_episodes: detail.episode_count(),
            updated_at: api_transport::now_ms(),
            work_key: format!("{}\u{1f}{}", detail.title, detail.year),
            duanju: false,
            synced: None,
            wire: serde_json::Value::Null,
        };
        api::save_progress(&base, &token, &progress)
            .await
            .expect("save progress");

        let records = api::playrecords(&base, &token).await.expect("playrecords");
        let stored = records
            .iter()
            .find(|r| r.key == progress.key)
            .expect("stored record");
        assert_eq!(stored.episode_index, 1, "1-based episode index round trip");
        assert!(
            (stored.position - 37.5).abs() < 0.001,
            "seconds are not scaled"
        );
        assert!((stored.duration - 1201.5).abs() < 0.001);
        assert_eq!(stored.year, "2026");
        assert_eq!(stored.total_episodes, 2);
        assert_eq!(stored.synced, Some(true));

        progress.position = 300.0;
        progress.updated_at = api_transport::now_ms();
        progress.synced = None;
        api::save_progress(&base, &token, &progress)
            .await
            .expect("update progress");
        let updated = api::playrecords(&base, &token).await.expect("playrecords");
        let same: Vec<&ProgressEntry> = updated.iter().filter(|r| r.key == progress.key).collect();
        assert_eq!(same.len(), 1, "re-saving the same key updates in place");
        assert!((same[0].position - 300.0).abs() < 0.001);

        // Short-drama records keep `is_duanju` so a resume can reopen the
        // portrait stage; a normal record must not overwrite it with false.
        progress.duanju = true;
        progress.position = 42.0;
        progress.updated_at = api_transport::now_ms();
        api::save_progress(&base, &token, &progress)
            .await
            .expect("save portrait progress");
        let portrait = api::playrecords(&base, &token)
            .await
            .expect("playrecords");
        let stored_portrait = portrait
            .iter()
            .find(|record| record.key == progress.key)
            .expect("portrait record");
        assert!(stored_portrait.duanju, "is_duanju survives the round trip");
        assert!((stored_portrait.position - 42.0).abs() < 0.001);

        use moontv_native::model::LibraryList;
        assert!(api::delete_library_selection(&base, &token, LibraryList::History, &Default::default()).await.is_err());
        assert!(api::delete_library_selection(&base, &token, LibraryList::History, &[("bad".into(),0)].into()).await.is_err());
        let mut other = progress.clone();
        other.id = "kept".into();
        other.key = format!("{}+kept", other.source);
        api::save_progress(&base, &token, &other).await.unwrap();
        let stale = [(progress.key.clone(),progress.updated_at.saturating_sub(1))].into();
        let kept = api::delete_library_selection(&base, &token, LibraryList::History, &stale).await.unwrap();
        assert_eq!(kept, vec![progress.key.clone()]);
        let selected = [(progress.key.clone(),progress.updated_at)].into();
        assert!(api::delete_library_selection(&base, &token, LibraryList::History, &selected).await.unwrap().is_empty());
        let remaining = api::playrecords(&base, &token).await.unwrap();
        assert!(remaining.iter().any(|r| r.key == other.key));
        assert!(!remaining.iter().any(|r| r.key == progress.key));

        // --- transparent refresh ---------------------------------------
        let stale = stale_token(&token, |value| {
            value["timestamp"] = serde_json::json!(
                api_transport::now_ms().saturating_sub(api_transport::ACCESS_AGE_MS + 60_000)
            );
        });
        api_transport::install(&base, &stale, "d1");
        let refreshed = api::favorites(&base, &stale)
            .await
            .expect("refresh then retry");
        assert!(refreshed.iter().any(|f| f.key == favorite.key));
        let renewed = api_transport::current_token().expect("renewed token");
        assert_ne!(renewed, stale, "the client keeps the rotated access token");
        api_transport::clear();

        // --- refresh window closed -------------------------------------
        let expired = stale_token(&token, |value| {
            value["refreshExpires"] =
                serde_json::json!(api_transport::now_ms().saturating_sub(1000));
        });
        api_transport::install(&base, &expired, "d1");
        let closed = api::favorites(&base, &expired).await;
        assert!(
            matches!(closed, Err(ApiError::Unauthorized)),
            "past 60 days the client must report an expired session, got {closed:?}"
        );
        api_transport::clear();

        // --- logout revokes --------------------------------------------
        api_transport::install(&base, &renewed, "d1");
        let logout = api_transport::take_logout().expect("logout request");
        let response = api_transport::raw(logout, 20).await.expect("logout call");
        assert!((200..300).contains(&response.status()), "logout accepted");

        api_transport::install(&base, &renewed, "d1");
        let revoked = api::favorites(&base, &renewed).await;
        assert!(
            matches!(revoked, Err(ApiError::Unauthorized)),
            "a revoked session cannot refresh, got {revoked:?}"
        );
        api_transport::clear();

        // --- cleanup ----------------------------------------------------
        let again = api::login(&base, &user, &pass).await.expect("second login");
        api::delete_favorite(&base, &again.token, &favorite.key)
            .await
            .expect("delete favorite");
        let empty = api::favorites(&base, &again.token)
            .await
            .expect("favorites");
        assert!(empty.is_empty(), "deleting by key clears only that entry");

        let member = "fixture_member";
        let first = "isolated-member-pass";
        let second = "isolated-member-updated";
        assert!(moontv_native::account::register(&base, member, first, "").await.is_err());
        assert!(moontv_native::account::register(&base, member, first, "invalid-fixture").await.is_err());
        moontv_native::account::register(&base, member, first, "local-invite-only").await.expect("register invited fixture member");
        assert!(moontv_native::account::register(&base, member, first, "local-invite-only").await.is_err());
        let member_session = api::login(&base, member, first).await.expect("member login");
        {
            let tv_owner=api::authenticate(&base,&user,&pass).await.expect("fresh owner session");
            let owner_tv=tv::TelevisionReceiver::register(&base,&tv_owner.token).await.expect("owner receiver");
            let member_tv=tv::TelevisionReceiver::register(&base,&member_session.token).await.expect("member receiver");
            for (credential, own, other) in [(&tv_owner.token, owner_tv.id(),member_tv.id()), (&member_session.token,member_tv.id(),owner_tv.id())] {
                api_transport::install(&base,credential,&member_session.storage);
                let visible=tv::devices(&base,credential).await.unwrap();
                assert!(visible.iter().any(|d|d.device_id==own));
                assert!(!visible.iter().any(|d|d.device_id==other));
            }
        }
        let prefs = moontv_native::account::EmailSettings {
            email: "member@example.invalid".into(),
            email_notifications: true,
        };
        let saved = moontv_native::account::save_email(&base, &member_session.token, &prefs).await.expect("save member email");
        assert_eq!(saved,prefs);
        moontv_native::account::change_password(&base,&member_session.token,second).await.expect("change member password");
        assert!(api::login(&base,member,first).await.is_err());
        api::login(&base,member,second).await.expect("member login after password change");

        if env("MOONTV_DISPOSABLE_CONFIG").as_deref()==Some("temporary-sqlite"){
            use moontv_native::admin_recovery::{self as recovery, Action};
            let owner=api::login(&base,&user,&pass).await.unwrap();
            verify_delivery(&base,&owner.token,&require("MOONTV_CONTRACT_FIXTURE_MEDIA")).await;
            verify_admin_live_and_migration(&base,&owner.token).await;
            let original=recovery::preview(&base,&owner.token).await.unwrap();
            let backup=recovery::backup(&base,&owner.token,"fixture",&original).await.unwrap();
            recovery::execute(&base,&owner.token,"fixture",Action::Reload,&original,None).await.unwrap();
            let before=recovery::preview(&base,&owner.token).await.unwrap();
            assert!(recovery::execute(&base,&owner.token,"other-profile",Action::Reset,&before,Some(&backup)).await.is_err());
            recovery::execute(&base,&owner.token,"fixture",Action::Reset,&before,Some(&backup)).await.unwrap();
            let after=recovery::preview(&base,&owner.token).await.unwrap(); assert_ne!(after,before);
            recovery::execute(&base,&owner.token,"fixture",Action::Restore,&after,Some(&backup)).await.unwrap();
            assert_eq!(recovery::preview(&base,&owner.token).await.unwrap(),before);
        }
        println!("live contract: client paths verified against {base}");
    });
}

async fn verify_offline_resume(profile: &str, base: &str) {
    use moontv_native::offline::{self, Episode};
    use std::time::Duration;
    let e = Episode {
        source: "fixture".into(),
        id: "resume".into(),
        title: "中断与修复".into(),
        ..Default::default()
    };
    let url = format!("{}/resume/index.m3u8", base.trim_end_matches('/'));
    let wait = |phase: &'static str, min: u64| {
        let e = e.clone();
        async move {
            tokio::time::timeout(Duration::from_secs(15), async {
                loop {
                    if offline::tasks(profile)
                        .iter()
                        .any(|t| t.episode == e && t.phase == phase && t.objects as u64 >= min)
                    {
                        break;
                    }
                    tokio::time::sleep(Duration::from_millis(10)).await;
                }
            })
            .await
            .expect("offline task reached expected phase");
        }
    };
    offline::start(profile, e.clone(), Some(&url)).unwrap();
    wait("下载中", 1).await;
    offline::pause(profile, &e);
    wait("已暂停", 1).await;
    assert!(offline::playback(profile, &e).is_none());
    offline::start(profile, e.clone(), None).unwrap();
    wait("已完成", 3).await;
    let (folder, _) = offline::complete(profile, &e).unwrap();
    let damaged = std::fs::read_dir(&folder)
        .unwrap()
        .flatten()
        .map(|e| e.path())
        .find(|p| std::fs::read(p).ok().is_some_and(|b| b == vec![18; 1024]))
        .unwrap();
    std::fs::write(&damaged, vec![55; 1024]).unwrap();
    offline::start(profile, e.clone(), None).unwrap();
    wait("已完成", 3).await;
    assert_eq!(std::fs::read(damaged).unwrap(), vec![18; 1024]);
    let hits: Vec<u32> = serde_json::from_str(
        &ureq::get(&format!("{base}/resume/hits"))
            .call()
            .unwrap()
            .into_string()
            .unwrap(),
    )
    .unwrap();
    assert_eq!(hits[0], 1, "completed segment must be reused");
    assert_eq!(hits[2], 2, "same-size corruption must be repaired once");
    offline::remove(profile, &e).unwrap();
}

async fn verify_script_registry(base: &str, token: &str) {
    use moontv_native::admin_scripts as scripts;
    use serde_json::json;
    let (empty, template) = scripts::list(base, token).await.unwrap();
    let body = json!({"action":"save","key":"native-fixture","name":"隔离脚本","code":template,"enabled":false});
    let saved = scripts::update(base, token, &empty, body.clone())
        .await
        .unwrap();
    let id = saved["item"]["id"].as_str().unwrap();
    let (rows, _) = scripts::list(base, token).await.unwrap();
    for hook in scripts::HOOKS {
        let outcome=scripts::test(base,token,&body,hook,r#"{"keyword":"本地夹具","sourceId":"main","id":"1","page":1,"playUrl":"fixture.mp4","episodeIndex":0}"#,"{}").await.unwrap();
        assert_eq!(outcome["ok"], true, "{hook}: {outcome}");
        assert!(outcome["durationMs"].is_number() && outcome["logs"].is_array());
    }
    let invalid = json!({"key":"broken","name":"坏语法","code":"return {"});
    assert_eq!(
        scripts::test(base, token, &invalid, "getSources", "{}", "{}")
            .await
            .unwrap()["ok"],
        false
    );
    scripts::update(
        base,
        token,
        &rows,
        json!({"action":"toggle_enabled","id":id}),
    )
    .await
    .unwrap();
    assert!(
        scripts::update(base, token, &rows, json!({"action":"delete","id":id}))
            .await
            .is_err()
    );
    let (rows, _) = scripts::list(base, token).await.unwrap();
    scripts::update(base, token, &rows, json!({"action":"delete","id":id}))
        .await
        .unwrap();
    let (now, _) = scripts::list(base, token).await.unwrap();
    assert_eq!(now.len(), empty.len());
}

async fn verify_group_access(base: &str, token: &str, username: &str) {
    use moontv_native::admin_access::{self as access, Group};
    let name = "回环测试组";
    let first = Group {
        name: name.into(),
        enabled_apis: vec!["fixture-a".into()],
        permissions: vec!["live".into()],
    };
    access::change_group(base, token, None, &first, false)
        .await
        .expect("add test group");
    assert!(
        access::change_group(base, token, None, &first, false)
            .await
            .is_err()
    );
    {
        use moontv_native::settings_sync as cloud;
        let signed = moontv_native::api::login(base, username, "fixture-account-only")
            .await
            .unwrap();
        assert_eq!(cloud::mode(base, &signed.token).await.unwrap(), "auto");
        let empty = cloud::pull(base, &signed.token).await.unwrap();
        let mut prefs = moontv_native::model::Settings::default();
        let current = cloud::values(&prefs);
        let uploaded = cloud::backup(base, &signed.token, &empty, &current)
            .await
            .unwrap();
        assert!(uploaded.timestamp.is_some());
        assert!(
            cloud::backup(base, &signed.token, &empty, &current)
                .await
                .is_err()
        );
        prefs.seek_seconds = 17;
        let local = cloud::values(&prefs);
        let changed = cloud::backup(base, &signed.token, &uploaded, &local)
            .await
            .unwrap();
        prefs.seek_seconds = 2;
        let edited = cloud::values(&prefs);
        assert!(cloud::merge(&current, &edited, &changed.data).is_err());
        cloud::apply(&mut prefs, &changed.data).unwrap();
        assert_eq!(prefs.seek_seconds, 17);
        // The test has a single session-bound transport, just like the application.
        // Restore its owner binding before testing the admin-only operations below.
        moontv_native::api_transport::install(base, token, "d1");
    }
    let before = access::user(base, token, username).await.unwrap();
    let assigned = access::assign(base, token, &before, true, &[name.into()])
        .await
        .expect("assign test group");
    assert!(
        access::assign(base, token, &before, true, &[])
            .await
            .is_err()
    );
    let restricted = access::assign(base, token, &assigned, false, &["fixture-c".into()])
        .await
        .expect("set per-user sources");
    assert_eq!(restricted.tags, assigned.tags);
    let second = "batch-member-fixture";
    moontv_native::admin::user_action(base, token, "add", second, "batch-test-only")
        .await
        .unwrap();
    let names = vec![username.to_owned(), second.to_owned()];
    let both = access::batch_members(base, token, &names).await.unwrap();
    access::assign_batch(base, token, &both, &[name.into()])
        .await
        .unwrap();
    assert!(access::assign_batch(base, token, &both, &[]).await.is_err());
    let batch = access::batch_members(base, token, &names).await.unwrap();
    assert!(batch.iter().all(|u| u.tags == [name]));
    let member = moontv_native::api::login(base, second, "batch-test-only")
        .await
        .unwrap();
    let sites = moontv_native::api::source_sites(base, &member.token)
        .await
        .unwrap();
    assert!(
        sites.iter().any(|s| s.key == "fixture-a") && !sites.iter().any(|s| s.key == "fixture-c")
    );
    assert!(access::directory(base, &member.token).await.is_err());
    moontv_native::api_transport::install(base, token, "d1");
    moontv_native::admin::user_action(base, token, "deleteUser", second, "")
        .await
        .unwrap();
    let inherited = access::assign(base, token, &restricted, false, &[])
        .await
        .expect("inherit sources");
    assert!(inherited.enabled_apis.is_empty());
    let changed = Group {
        permissions: vec!["web_live".into()],
        ..first.clone()
    };
    access::change_group(base, token, Some(&first), &changed, false)
        .await
        .unwrap();
    assert!(
        access::change_group(base, token, Some(&first), &first, true)
            .await
            .is_err()
    );
    access::change_group(base, token, Some(&changed), &changed, true)
        .await
        .unwrap();
    assert!(
        access::user(base, token, username)
            .await
            .unwrap()
            .tags
            .is_empty()
    );
}

async fn verify_delivery(base: &str, token: &str, fixture: &str) {
    use moontv_native::{admin, model::api_url};
    use serde_json::{Value, json};
    let fixture = fixture.trim_end_matches('/');
    assert_eq!(
        url::Url::parse(fixture).unwrap().host_str(),
        Some("127.0.0.1")
    );
    let stats = || async {
        let req = api_transport::request(format!("{fixture}/fixture-delivery"), "");
        serde_json::from_str::<Value>(api_transport::send(req, 8).await.unwrap().text()).unwrap()
    };
    let before = stats().await;
    for (path, config) in [
        (
            "api/admin/email",
            json!({"enabled":true,"provider":"smtp","smtp":{"host":"127.0.0.1","port":before["smtpPort"],"secure":false,"user":"fixture","password":"test","from":"instance@example.invalid"}}),
        ),
        (
            "api/admin/telegram",
            json!({"enabled":true,"botToken":"fixture-token","botUsername":"fixture_bot","webhookSecret":"fixture-secret","apiBaseUrl":fixture}),
        ),
    ] {
        let mut req = api_transport::request(api_url(base, path), token);
        req.method = "POST".into();
        req.headers
            .push(("Content-Type".into(), "application/json".into()));
        req.body = json!({"action":"save","config":config})
            .to_string()
            .into_bytes();
        api_transport::send(req, 10).await.unwrap();
    }
    admin::test_delivery(base, token, "EmailConfig", "recipient@example.invalid")
        .await
        .unwrap();
    admin::test_delivery(base, token, "TelegramConfig", "1337")
        .await
        .unwrap();
    admin::register_webhook(base, token).await.unwrap();
    let after = stats().await;
    for k in ["email", "sendMessage", "setWebhook", "setMyCommands"] {
        assert_eq!(
            after[k].as_u64(),
            Some(before[k].as_u64().unwrap() + 1),
            "{k}"
        );
    }
    let d = admin::discover(base, token, &format!("{fixture}/issuer"))
        .await
        .unwrap();
    admin::apply_discovery(base, token, &d).await.unwrap();
    assert!(admin::apply_discovery(base, token, &d).await.is_err());
}

async fn verify_admin_live_and_migration(base: &str, token: &str) {
    use moontv_native::{
        admin_catalog::{self as ac, LiveChange},
        admin_recovery::{self as ar, Action},
        model::api_url,
    };
    use serde_json::{Value, json};
    let initial = ac::live_options(base, token).await.unwrap();
    let hours = initial.interval + 1;
    let (changed, _) = ac::change_live_options(base, token, &initial, LiveChange::Interval(hours))
        .await
        .unwrap();
    assert_eq!(changed.interval, hours);
    assert!(
        ac::change_live_options(base, token, &initial, LiveChange::Interval(hours + 1))
            .await
            .is_err()
    );
    let (new, _) =
        ac::change_live_options(base, token, &changed, LiveChange::Rooms(!changed.rooms))
            .await
            .unwrap();
    assert_eq!(new.rooms, !changed.rooms);
    let (_, message) = ac::change_live_options(base, token, &new, LiveChange::Refresh)
        .await
        .unwrap();
    assert!(message.contains("未读到频道"));
    let initial_config = async {
        let req = api_transport::request(api_url(base, "api/admin/config"), token);
        serde_json::from_str::<Value>(api_transport::send(req, 10).await.unwrap().text())
                .unwrap()["Config"]
                .clone()
    }
    .await;
    let write = |config: Value| async move {
        let mut req = api_transport::request(api_url(base, "api/admin/config"), token);
        req.method = "POST".into();
        req.headers
            .push(("Content-Type".into(), "application/json".into()));
        req.body = config.to_string().into_bytes();
        api_transport::send(req, 10).await.unwrap();
    };
    let mut config = initial_config.clone();
    config["UserConfig"]["Users"] = json!([{"username":"fixture-legacy-oidc","role":"user","oidcSub":"fixture-identity","tags":[],"enabledApis":[],"banned":false}]);
    write(config).await;
    let fingerprint = ar::preview(base, token).await.unwrap();
    let protected = ar::backup(base, token, "fixture", &fingerprint)
        .await
        .unwrap();
    // This instance normalizes the legacy list to owner-only during config writes.
    let result = ar::execute(
        base,
        token,
        "fixture",
        Action::Migrate,
        &fingerprint,
        Some(&protected),
    )
    .await;
    assert!(matches!(result,Err(ApiError::BadResponse(ref m)) if m.contains("没有需要迁移")));
    assert!(
        moontv_native::admin_access::user(base, token, "fixture-legacy-oidc")
            .await
            .is_err()
    );
    write(initial_config).await;
}

#[test]
fn manual_legacy_migration() {
    use moontv_native::admin_recovery as recovery;
    let Some(base) = env("MOONTV_MIGRATION_BASE") else {
        return;
    };
    assert_eq!(
        url::Url::parse(&base).unwrap().host_str(),
        Some("127.0.0.1")
    );
    tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .unwrap()
        .block_on(async {
            let token = &require("MOONTV_MIGRATION_TOKEN");
            api_transport::install(&base, token, "d1");
            let preview = recovery::migration_preview(&base, token).await.unwrap();
            let saved = recovery::backup(&base, token, "migration-fixture", &preview)
                .await
                .unwrap();
            recovery::execute(
                &base,
                token,
                "migration-fixture",
                recovery::Action::Migrate,
                &preview,
                Some(&saved),
            )
            .await
            .unwrap();
            assert!(recovery::migration_preview(&base, token).await.is_err());
        });
}
