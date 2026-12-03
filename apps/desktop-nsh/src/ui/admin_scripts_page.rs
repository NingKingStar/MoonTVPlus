use super::*;
use crate::admin_scripts;
use serde_json::{Value, json};
#[derive(Clone, Copy)]
struct Editor {
    owner: Owner,
    rows: Signal<Vec<Value>>,
    template: Signal<String>,
    draft: Signal<Value>,
    serial: Signal<u64>,
    view: Signal<&'static str>,
    hook: Signal<&'static str>,
    payload: Signal<String>,
    config: Signal<String>,
    import: Signal<String>,
    pending: Signal<String>,
    reviewed_import: Signal<String>,
    busy: Signal<bool>,
    loaded: Signal<bool>,
    message: Signal<String>,
    output: Signal<String>,
}
impl Editor {
    fn edit(self, v: Value) {
        self.draft.set(v);
        self.view.set("edit");
        self.pending.set(String::new());
        self.output.set(String::new());
    }
    fn run(self, op: &'static str) {
        if self.busy.get_untracked() {
            return;
        }
        let draft = self.draft.get_untracked();
        let hook = self.hook.get_untracked();
        let payload = self.payload.get_untracked();
        let config = self.config.get_untracked();
        let rows = self.rows.get_untracked();
        let session = state::session().get_untracked();
        if op == "import" && self.reviewed_import.get_untracked() != self.import.get_untracked() {
            self.pending.set(String::new());
            self.message.set("草稿已改变，请重新预览导入键".into());
            return;
        }
        let body = match op {
            "import" => match serde_json::from_str::<Value>(&self.import.get_untracked()) {
                Ok(items) if items.is_array() => json!({"action":"import","items":items}),
                _ => {
                    self.message.set("请粘贴有效的 JSON 脚本数组".into());
                    return;
                }
            },
            _ => {
                let mut body = draft.clone();
                body["action"] = json!(op);
                body
            }
        };
        self.pending.set(String::new());
        self.busy.set(true);
        self.message.set("正在请求实例…".into());
        self.output.set(String::new());
        let token = self.serial.get_untracked() + 1;
        self.serial.set(token);
        self.owner.run(||{spawn(async move{
            let current=||self.serial.get_untracked()==token && state::session().get_untracked().generation==session.generation;
            let result: Result<&str,crate::api_transport::ApiError>=async{
                if op=="test"{
                    let r=admin_scripts::test(&session.base,&session.token,&draft,hook,&payload,&config).await?;
                    if current(){self.output.set(serde_json::to_string_pretty(&json!({"成功":r["ok"],"耗时毫秒":r["durationMs"],"日志":r["logs"],"返回":r["result"],"错误":r["error"]})).unwrap_or_default());}
                    return Ok(if r["ok"]==true{"实例测试成功"}else{"实例测试失败"});
                }
                if op!="read"{admin_scripts::update(&session.base,&session.token,&rows,body).await?;}
                let (items,template)=admin_scripts::list(&session.base,&session.token).await?;
                if current(){self.rows.set(items);self.loaded.set(true);self.template.set(template);self.view.set("list");self.import.set(String::new());}
                Ok(if op=="read"{"已读取目录"}else{"已保存并重新读取目录"})
            }.await;
            if !current(){return}self.busy.set(false);self.message.set(match result{Ok(s)=>s.into(),Err(e)=>e.message()});
        })});
    }
}
fn editor(value: Signal<String>, height: f32) -> AnyElement {
    input()
        .multiline(true)
        .value(move || value.get())
        .on_change(move |s: &str| value.set(s.into()))
        .h(px(height))
        .p(px(8.0))
        .bg(raised())
        .text_color(text_color())
        .into_element()
}
pub fn page() -> AnyElement {
    let e = Editor {
        owner: Owner::current(),
        rows: signal(vec![]),
        template: signal(String::new()),
        draft: signal(json!({})),
        serial: signal(0),
        view: signal("list"),
        hook: signal("getSources"),
        payload: signal("{}".into()),
        config: signal("{}".into()),
        import: signal(String::new()),
        pending: signal(String::new()),
        reviewed_import: signal(String::new()),
        busy: signal(false),
        loaded: signal(false),
        message: signal(String::new()),
        output: signal(String::new()),
    };
    e.run("read");
    page_scroll(view().gap(px(10.0)).child(page_head("片源脚本","编辑源码与测试参数，钩子由所连实例执行。",vec![button("返回",Btn::Ghost,state::back)]))
        .child(text(move||e.message.get()).text_color(muted()))
        .child(dynamic(move||{
            if e.busy.get(){return view().child(text("正在等待实例…").text_color(muted())).children((e.view.get_untracked()=="edit" && e.pending.get_untracked().is_empty()).then(||button("返回目录",Btn::Ghost,state::back))).into_element()}
            let mode=e.view.get();
            let mut v=view().gap(px(8.0));
            match mode{
            "import"=>{
                v=v.child(text("粘贴 JSON 数组；导入会更新已有同键脚本。").text_color(muted())).child(editor(e.import,230.0))
                    .child(button("预览导入键",Btn::Secondary,move||{
                        let Ok(rows)=serde_json::from_str::<Vec<Value>>(&e.import.get_untracked())else{e.message.set("脚本数组无效".into());return};
                        if rows.is_empty(){return}
                        e.reviewed_import.set(e.import.get_untracked());e.pending.set("import".into());e.message.set(format!("待更新 {}",rows.iter().map(|r|r["key"].as_str().unwrap_or("缺少键")).collect::<Vec<_>>().join("、")));
                    }));
            }
            "edit"=>{
                let draft=e.draft.get_untracked();
                for (k,label) in [("key","脚本键"),("name","名称"),("description","说明")]{
                    v=v.child(field(label,signal(draft[k].as_str().unwrap_or_default().into()),"",false,move|s|{e.draft.update(|r|r[k]=json!(s));},||{}));
                }
                v=v.child(text("脚本源码").text_color(muted())).child(input().multiline(true).value(draft["code"].as_str().unwrap_or_default().to_owned()).on_change(move|s:&str|e.draft.update(|r|r["code"]=json!(s))).h(px(260.0)).bg(raised()).text_color(text_color()))
                    .child(button("保存草稿到实例",Btn::Primary,move||e.pending.set("save".into())))
                    .child(text("测试钩子").text_color(text_color()))
                    .child(dynamic(move||view().flex_row().flex_wrap().gap(px(5.0)).children(admin_scripts::HOOKS.into_iter().map(|h|button(h,if e.hook.get()==h{Btn::Primary}else{Btn::Secondary},move||e.hook.set(h)))).into_element()))
                    .child(text("测试参数 JSON").text_color(muted())).child(editor(e.payload,80.0))
                    .child(text("钩子配置 JSON").text_color(muted())).child(editor(e.config,65.0))
                    .child(button("在实例上测试此钩子",Btn::Secondary,move||e.run("test")));
            }
            _=>{
                v=v.child(button("刷新脚本",Btn::Secondary,move||e.run("read")));
                if e.loaded.get(){
                    v=v.child(button("新建脚本",Btn::Secondary,move||e.edit(json!({"key":"","name":"","enabled":false,"code":e.template.get_untracked()}))))
                        .child(button("导入脚本",Btn::Secondary,move||{e.view.set("import");e.pending.set(String::new())}));
                }
                for row in e.rows.get(){let ed=row.clone();let toggle=row.clone();let name=row["name"].as_str().unwrap_or_default();
                    v=v.child(view().flex_row().gap(px(6.0)).items_center().child(text(format!("{name} · {}",if row["enabled"]==true{"已启用"}else{"已停用"})).text_color(text_color()))
                        .child(button("编辑",Btn::Secondary,move||e.edit(ed.clone())))
                        .child(button("切换启用状态",Btn::Secondary,move||{e.draft.set(toggle.clone());e.pending.set("toggle_enabled".into());}))
                        .child(button("删除",Btn::Danger,move||{e.draft.set(row.clone());e.pending.set("delete".into());})));
                }
            }}
            if mode!="list"{v=v.child(button("回脚本目录",Btn::Ghost,move||{e.view.set("list");e.pending.set(String::new());e.output.set(String::new());}));}
            v.into_element()
        })).child(dynamic(move||{
            let pending=e.pending.get();
            let op=match pending.as_str(){"save"=>"save","delete"=>"delete","import"=>"import","toggle_enabled"=>"toggle_enabled",_=>return view().into_element()};
            let target=e.draft.get_untracked();let name=if op=="import"{"预览的脚本"}else{target["name"].as_str().unwrap_or_default()};
            view().flex_row().gap(px(6.0)).child(button(format!("确认变更 · {name}"),Btn::Primary,move||e.run(op))).child(button("取消",Btn::Ghost,move||e.pending.set(String::new()))).into_element()
        })).child(text(move||e.output.get()).text_color(text_color())))
}
