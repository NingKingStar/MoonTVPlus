use super::*;
use crate::model::encode_query;
use serde_json::Value;

#[derive(Clone, Copy, PartialEq)]
enum Section {
    Search,
    Cms,
    Calendar,
    Bangumi(u64),
    Mixed,
    Overview,
    Credits,
    Related,
    Reviews(usize),
    AiReviews,
    Gallery(u64),
    Stills(u64, u64),
    Trailers,
    Seasons,
    Episodes(u64),
}

#[derive(Clone, Copy)]
struct Panel {
    owner: Owner,
    title: Signal<String>,
    tmdb: Signal<bool>,
    year: Signal<String>,
    selected: Signal<Option<(u64, String)>>,
    section: Signal<Section>,
    data: Signal<Value>,
    serial: Signal<u64>,
    message: Signal<String>,
}
fn field(v: &Value, keys: &[&str]) -> String {
    keys.iter()
        .find_map(|k| match &v[*k] {
            Value::String(s) if !s.is_empty() => Some(s.clone()),
            Value::Number(n) => Some(n.to_string()),
            _ => None,
        })
        .unwrap_or_default()
}
fn list(v: &Value, key: &str) -> Vec<Value> {
    v[key].as_array().cloned().unwrap_or_default()
}
fn words(v: &Value, key: &str) -> String {
    list(v, key)
        .into_iter()
        .filter_map(|r| {
            r.as_str()
                .map(str::to_owned)
                .or_else(|| r["name"].as_str().map(str::to_owned))
        })
        .collect::<Vec<_>>()
        .join("、")
}
async fn mixed(
    base: &str,
    token: &str,
    title: &str,
    year: &str,
    tmdb: bool,
    id: u64,
    kind: &str,
) -> Result<Value, crate::api_transport::ApiError> {
    use crate::account::account_json;
    let q = encode_query(title);
    let mut result = Vec::new();
    let mut seen = std::collections::HashSet::new();
    let mut messages = vec![];
    for provider in [tmdb, !tmdb] {
        let other = async {
            let (number, media) = if provider == tmdb {
                (id, kind.to_owned())
            } else {
                let path = if provider {
                    format!("api/tmdb/search?query={q}")
                } else {
                    format!("api/douban/search?q={q}")
                };
                let search = account_json(base, token, &path, "GET", None)
                    .await
                    .map_err(|e| e.message())?;
                let exact: Vec<_> = list(&search, if provider { "results" } else { "data" })
                    .into_iter()
                    .filter(|r| {
                        let date = field(r, &["year", "release_date", "first_air_date"]);
                        field(r, &["title", "name"]) == title
                            && (year.is_empty() || date.get(..4) == Some(year))
                            && (!provider
                                || matches!(r["media_type"].as_str(), Some("tv" | "movie")))
                    })
                    .collect();
                let [matched] = exact.as_slice() else {
                    return Err("没有唯一的同名同年条目".into());
                };
                (
                    field(matched, &["id"]).parse().map_err(|_| "编号无效")?,
                    field(matched, &["media_type", "type"]),
                )
            };
            let path = if provider {
                format!("api/tmdb-recommendations?title={q}&cachedId={media}:{number}")
            } else {
                format!("api/douban-recommendations?id={number}")
            };
            account_json(base, token, &path, "GET", None)
                .await
                .map_err(|e| e.message())
        }
        .await;
        let name = if provider { "TMDB" } else { "豆瓣" };
        match other {
            Ok(rows) => {
                for mut row in list(&rows, "recommendations") {
                    let key = field(&row, &["title", "name"]);
                    if !key.is_empty() && seen.insert((key, field(&row, &["year", "release_date"])))
                    {
                        row["provider"] = name.into();
                        result.push(row);
                    }
                }
            }
            Err(e) => messages.push(format!("{name} · {e}")),
        }
    }
    if result.is_empty() && !messages.is_empty() {
        return Err(crate::api_transport::ApiError::BadResponse(
            messages.join("；"),
        ));
    }
    Ok(serde_json::json!({"recommendations":result,"provider_status":messages}))
}
impl Panel {
    fn load(self, section: Section) {
        let session = state::session().get_untracked();
        let title = encode_query(&self.title.get_untracked());
        let tmdb = self.tmdb.get_untracked();
        let (id, kind) = self.selected.get_untracked().unwrap_or_default();
        if section == Section::Cms {
            self.serial.update(|n| *n += 1);
            self.section.set(section);
            let candidate =
                state::selected_candidate().filter(|c| c.title == self.title.get_untracked());
            self.data.set(candidate.map_or(Value::Null,|c|serde_json::json!({"title":c.title,"year":c.year,"overview":c.desc,"type":c.kind,"remarks":c.remarks,"source":c.source_name})));
            self.message.set(if self.data.get_untracked().is_null() {
                "当前片源没有可读资料".into()
            } else {
                String::new()
            });
            return;
        }
        let path = match (tmdb, section) {
            (_, Section::Calendar) => "api/bangumi/calendar".into(),
            (_, Section::Bangumi(id)) => format!("api/bangumi/subject?id={id}"),
            (_, Section::Mixed) => String::new(),
            (true, Section::Search) => format!("api/tmdb/search?query={title}"),
            (false, Section::Search) => format!("api/douban/search?q={title}"),
            (true, Section::Overview) => format!("api/tmdb/detail?id={id}&type={kind}"),
            (false, Section::Overview) => format!("api/douban/detail?id={id}"),
            (true, Section::Credits) => format!("api/tmdb/credits?id={id}&type={kind}"),
            (true, Section::Related) => {
                format!("api/tmdb-recommendations?title={title}&cachedId={kind}:{id}")
            }
            (false, Section::Related) => format!("api/douban-recommendations?id={id}"),
            (false, Section::Reviews(start)) => {
                format!("api/douban-comments?id={id}&start={start}&limit=20")
            }
            (_, Section::AiReviews) => format!("api/ai-comments?name={title}&count=5"),
            (true, Section::Gallery(page)) => {
                format!("api/tmdb/images?id={id}&type={kind}&page={page}&pageSize=12")
            }
            (true, Section::Stills(season, episode)) => {
                format!("api/tmdb/episode-images?id={id}&season={season}&episode={episode}")
            }
            (true, Section::Trailers) => format!("api/tmdb/videos?id={id}&type={kind}"),
            (true, Section::Seasons) => format!("api/tmdb/seasons?tvId={id}"),
            (true, Section::Episodes(n)) => format!("api/tmdb/episodes?id={id}&season={n}"),
            _ => return,
        };
        let serial = self.serial.get_untracked() + 1;
        self.serial.set(serial);
        self.section.set(section);
        self.data.set(Value::Null);
        self.message.set("正在查询…".into());
        self.owner.run(|| {
            spawn(async move {
                let result = if section == Section::Mixed {
                    mixed(
                        &session.base,
                        &session.token,
                        &self.title.get_untracked(),
                        &self.year.get_untracked(),
                        tmdb,
                        id,
                        &kind,
                    )
                    .await
                } else {
                    crate::account::account_json_timeout(
                        &session.base,
                        &session.token,
                        &path,
                        "GET",
                        None,
                        if section == Section::AiReviews {
                            90
                        } else {
                            30
                        },
                    )
                    .await
                };
                if self.serial.get_untracked() != serial
                    || state::session().get_untracked().generation != session.generation
                {
                    return;
                }
                match result {
                    Ok(data) if data["error"].is_string() => {
                        self.message.set(field(&data, &["error"]))
                    }
                    Ok(data) => {
                        self.message.set(String::new());
                        self.data.set(data);
                    }
                    Err(e) => self.message.set(e.message()),
                }
            })
        });
    }

    fn content(self) -> AnyElement {
        let data = self.data.get();
        let section = self.section.get();
        let tmdb = self.tmdb.get();
        let mut items = Vec::new();
        match section {
            Section::Calendar => {
                let input_id = signal(String::new());
                let lookup = move || match input_id.get().trim().parse::<u64>() {
                    Ok(id) if id > 0 => self.load(Section::Bangumi(id)),
                    _ => state::toast("请输入有效的 Bangumi 条目编号", ToastTone::Error),
                };
                items.push(super::field(
                    "Bangumi 条目编号",
                    input_id,
                    "可从原站条目网址取得",
                    false,
                    |_| {},
                    lookup,
                ));
                items.push(button("读取条目", Btn::Secondary, lookup));
                let title = self.title.get();
                let mut seen = std::collections::HashSet::new();
                for row in data
                    .as_array()
                    .into_iter()
                    .flatten()
                    .flat_map(|d| list(d, "items"))
                {
                    if let Some(id) = row["id"].as_u64()
                        && [row["name"].as_str(), row["name_cn"].as_str()]
                            .contains(&Some(title.as_str()))
                        && seen.insert(id)
                    {
                        items.push(button(
                            format!(
                                "{} · {}",
                                field(&row, &["name_cn", "name"]),
                                field(&row, &["air_date"])
                            ),
                            Btn::Secondary,
                            move || self.load(Section::Bangumi(id)),
                        ));
                    }
                }
                if seen.is_empty() && !data.is_null() {
                    items.push(
                        text("本周放送中没有同名条目")
                            .text_color(muted())
                            .into_element(),
                    );
                }
            }
            Section::Cms | Section::Bangumi(_) => {
                for key in [
                    "source", "name_cn", "name", "title", "year", "date", "type", "remarks",
                    "overview", "summary",
                ] {
                    let value = field(&data, &[key]);
                    if !value.is_empty() {
                        items.push(text(value).text_color(text_color()).into_element());
                    }
                }
                if let Section::Bangumi(id) = section {
                    items.push(button(
                        "打开 Bangumi 原条目",
                        Btn::Secondary,
                        move || {
                            let _answer =
                                nsh_core::element::open_url(format!("https://bgm.tv/subject/{id}"));
                        },
                    ));
                }
            }
            Section::Search => {
                for r in list(&data, if tmdb { "results" } else { "data" }) {
                    let Ok(id) = field(&r, &["id"]).parse::<u64>() else {
                        continue;
                    };
                    let kind = field(&r, &["media_type", "type"]);
                    if tmdb && !matches!(kind.as_str(), "tv" | "movie") {
                        continue;
                    }
                    let title = field(&r, &["title", "name"]);
                    let date = field(&r, &["year", "release_date", "first_air_date"]);
                    items.push(button(
                        format!("{title}  {date}  {kind}"),
                        Btn::Secondary,
                        move || {
                            self.selected.set(Some((id, kind.clone())));
                            self.load(Section::Overview);
                        },
                    ));
                }
            }
            Section::Overview => {
                for line in [
                    field(&data, &["title", "name"]),
                    field(&data, &["original_title", "original_name"]),
                    field(&data, &["year", "release_date", "first_air_date"]),
                    words(&data, "genres"),
                    words(&data, "directors"),
                    words(&data, "actors"),
                    field(&data, &["overview", "intro", "summary"]),
                    field(&data, &["vote_average"]),
                    field(&data["rating"], &["value"]),
                ] {
                    if !line.is_empty() {
                        items.push(text(line).text_color(text_color()).into_element())
                    }
                }
            }
            Section::Gallery(_) | Section::Stills(_, _) => {
                let mut unique = std::collections::HashSet::new();
                for r in list(&data, "list") {
                    let file = field(&r, &["file_path"]);
                    let Some(name) = file.strip_prefix('/') else {
                        continue;
                    };
                    if name.is_empty()
                        || !name
                            .bytes()
                            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'.' | b'_' | b'-'))
                        || !unique.insert(file.clone())
                    {
                        continue;
                    }
                    let url = format!("https://image.tmdb.org/t/p/w780/{name}");
                    let failed = signal(false);
                    items.push(
                        view()
                            .w_full()
                            .h(px(265.0))
                            .bg(rail_panel())
                            .items_center()
                            .justify_center()
                            .child(dynamic(move || {
                                if failed.get() {
                                    return text("图片暂不可用").text_color(muted()).into_element();
                                }
                                image(url.clone())
                                    .w_full()
                                    .h_full()
                                    .object_fit(ResizeMode::Contain)
                                    .on_error(move |_: &str| failed.set(true))
                                    .into_element()
                            }))
                            .into_element(),
                    );
                }
                if let Section::Gallery(requested) = section {
                    let page = data["page"].as_u64().unwrap_or(requested);
                    if page > 1 {
                        items.push(button("上一页图片", Btn::Secondary, move || {
                            self.load(Section::Gallery(page - 1))
                        }))
                    }
                    if data["totalPages"].as_u64().unwrap_or(0) > page {
                        items.push(button("下一页图片", Btn::Secondary, move || {
                            self.load(Section::Gallery(page + 1))
                        }))
                    }
                }
            }
            Section::Credits | Section::Reviews(_) | Section::AiReviews | Section::Episodes(_) => {
                let keys: &[&str] = match section {
                    Section::Credits => &["cast", "crew"],
                    Section::Episodes(_) => &["episodes"],
                    _ => &["comments"],
                };
                for key in keys {
                    for r in list(&data, key) {
                        let label = [
                            field(&r, &["episode_number", "userName", "name"]),
                            field(&r, &["character", "job", "time", "air_date"]),
                            field(&r, &["content", "overview"]),
                        ]
                        .into_iter()
                        .filter(|s| !s.is_empty())
                        .collect::<Vec<_>>()
                        .join(" · ");
                        if let Section::Episodes(season) = section
                            && let Some(n) = r["episode_number"].as_u64()
                        {
                            items.push(button(
                                format!("本集剧照 · 第 {n} 集"),
                                Btn::Secondary,
                                move || self.load(Section::Stills(season, n)),
                            ));
                        }
                        if !label.is_empty() {
                            items.push(text(label).text_color(text_color()).into_element());
                        }
                    }
                }
                if let Section::Reviews(start) = section {
                    if start > 0 {
                        items.push(button("上一页影评", Btn::Secondary, move || {
                            self.load(Section::Reviews(start.saturating_sub(20)))
                        }))
                    }
                    if data["hasMore"] == true {
                        items.push(button("下一页影评", Btn::Secondary, move || {
                            self.load(Section::Reviews(start + 20))
                        }))
                    }
                }
            }
            Section::Related | Section::Mixed => {
                for m in list(&data, "provider_status") {
                    if let Some(msg) = m.as_str() {
                        items.push(text(msg.to_owned()).text_color(muted()).into_element());
                    }
                }
                for r in list(&data, "recommendations") {
                    let title = field(&r, &["title", "name"]);
                    if !title.is_empty() {
                        let provider =
                            r["provider"]
                                .as_str()
                                .unwrap_or(if tmdb { "TMDB" } else { "豆瓣" });
                        items.push(button(
                            format!("{provider} · {title}"),
                            Btn::Secondary,
                            move || state::search_for(title.clone()),
                        ))
                    }
                }
            }
            Section::Seasons => {
                for r in list(&data, "seasons") {
                    if let Some(n) = r["season_number"].as_u64() {
                        items.push(button(
                            format!(
                                "{} · {} 集",
                                field(&r, &["name"]),
                                field(&r, &["episode_count"])
                            ),
                            Btn::Secondary,
                            move || self.load(Section::Episodes(n)),
                        ))
                    }
                }
            }
            Section::Trailers => {
                for r in list(&data, "videos") {
                    let key = field(&r, &["key"]);
                    if !key.is_empty()
                        && key
                            .bytes()
                            .all(|b| b.is_ascii_alphanumeric() || b == b'_' || b == b'-')
                        && r["site"] == "YouTube"
                    {
                        items.push(button(
                            format!("在浏览器播放 · {}", field(&r, &["name"])),
                            Btn::Secondary,
                            move || {
                                let _answer = nsh_core::element::open_url(format!(
                                    "https://www.youtube.com/watch?v={key}"
                                ));
                            },
                        ));
                    }
                }
            }
        }
        if items.is_empty() && !data.is_null() {
            items.push(text("资料源未返回条目").text_color(muted()).into_element());
        }
        view().gap(px(8.0)).children(items).into_element()
    }
}
pub fn page(title: String, year: String) -> AnyElement {
    let panel = Panel {
        owner: Owner::current(),
        title: signal(title.clone()),
        year: signal(year.clone()),
        tmdb: signal(false),
        selected: signal(None),
        section: signal(Section::Search),
        data: signal(Value::Null),
        serial: signal(0),
        message: signal(String::new()),
    };
    let comments = signal(false);
    let session = state::session().get_untracked();
    spawn(async move {
        use crate::api_transport::{request, send};
        if let Ok(r) = send(request(session.base.clone(), &session.token), 20).await
            && let Ok(config) = editorial::public_settings::<Value>(r.text())
            && state::session().get_untracked().generation == session.generation
        {
            comments.set(config["AIConfig"]["EnableAIComments"] == true);
        }
    });
    panel.load(Section::Search);
    page_scroll(
        view()
            .gap(px(12.0))
            .child(page_head(
                "作品资料",
                format!("{title}  {year} · 按片名和年份确认条目"),
                vec![button("返回详情", Btn::Ghost, state::back)],
            ))
            .child(dynamic(move || {
                view()
                    .flex_row()
                    .gap(px(8.0))
                    .flex_wrap()
                    .child(button(
                        "片源资料",
                        if panel.section.get() == Section::Cms {
                            Btn::Primary
                        } else {
                            Btn::Secondary
                        },
                        move || {
                            panel.selected.set(None);
                            panel.load(Section::Cms)
                        },
                    ))
                    .child(button(
                        "Bangumi",
                        if matches!(panel.section.get(), Section::Calendar | Section::Bangumi(_)) {
                            Btn::Primary
                        } else {
                            Btn::Secondary
                        },
                        move || {
                            panel.selected.set(None);
                            panel.load(Section::Calendar)
                        },
                    ))
                    .children([("豆瓣", false), ("TMDB", true)].into_iter().map(
                        |(name, source)| {
                            button(
                                name,
                                if panel.tmdb.get() == source
                                    && !matches!(
                                        panel.section.get(),
                                        Section::Calendar | Section::Bangumi(_) | Section::Cms
                                    )
                                {
                                    Btn::Primary
                                } else {
                                    Btn::Secondary
                                },
                                move || {
                                    panel.selected.set(None);
                                    panel.tmdb.set(source);
                                    panel.load(Section::Search)
                                },
                            )
                        },
                    ))
                    .into_element()
            }))
            .child(dynamic(move || {
                let mut tabs = Vec::new();
                if let Some((_, kind)) = panel.selected.get() {
                    tabs.extend([
                        ("重选条目", Section::Search),
                        ("作品简介", Section::Overview),
                        ("本来源推荐", Section::Related),
                        ("混合推荐", Section::Mixed),
                    ]);
                    if comments.get() {
                        tabs.push(("AI 生成评论", Section::AiReviews));
                    }
                    if panel.tmdb.get() {
                        tabs.push(("海报与剧照", Section::Gallery(1)));
                        tabs.extend([("演职员", Section::Credits), ("预告片", Section::Trailers)]);
                        if kind == "tv" {
                            tabs.push(("分季", Section::Seasons));
                        }
                    } else {
                        tabs.push(("影评", Section::Reviews(0)))
                    }
                }
                view()
                    .flex_row()
                    .flex_wrap()
                    .gap(px(6.0))
                    .children(tabs.into_iter().map(|(name, section)| {
                        button(
                            name,
                            if panel.section.get() == section {
                                Btn::Primary
                            } else {
                                Btn::Secondary
                            },
                            move || {
                                if section == Section::Search {
                                    panel.selected.set(None);
                                }
                                panel.load(section)
                            },
                        )
                    }))
                    .into_element()
            }))
            .child(dynamic(move || {
                let msg = panel.message.get();
                view()
                    .flex_row()
                    .gap(px(8.0))
                    .child(text(msg.clone()).text_color(muted()))
                    .children((!msg.is_empty() && msg != "正在查询…").then(|| {
                        button("重试", Btn::Secondary, move || {
                            panel.load(panel.section.get_untracked())
                        })
                    }))
                    .into_element()
            }))
            .child(dynamic(move || panel.content())),
    )
}
