//! Add whole books from a list without changing the shelf or the playing album.
//! Only an explicit confirmation writes. Keep the order of clicks across pages.
use super::*;
use std::collections::HashSet;

#[derive(Clone)]
pub(super) struct Catalog {
    ticket: Uuid,
    list: Uuid,
    revision: i64,
    name: String,
    present: HashSet<Uuid>,
    chosen: Vec<(Uuid, String)>,
    query: String,
    cursors: Vec<String>,
    page: Books,
    review: Option<usize>,
}
const MAX: usize = 100;

impl Reader {
    pub(super) fn begin_catalog(&mut self, key: &str) -> Result<Panel> {
        let (list, revision) = list_key(key)?;
        let c = self
            .list_view
            .current
            .as_ref()
            .filter(|v| v.collection_id == list && v.revision == revision)
            .ok_or(EDIT)?;
        let name = title(c).into();
        let present = c
            .items
            .iter()
            .filter(|e| e.source_track_id.is_none())
            .map(|e| e.item_id)
            .collect();
        let page = self.online(async |s| s.books(Section::Catalog, "", None, PAGE).await)?;
        self.draw_catalog(Catalog {
            ticket: Uuid::new_v4(),
            list,
            revision,
            name,
            present,
            chosen: vec![],
            query: String::new(),
            cursors: vec![],
            page,
            review: None,
        })
    }
    pub(super) fn edit_catalog(
        &mut self,
        op: &str,
        key: &str,
        value: &str,
        arg: i64,
    ) -> Result<Panel> {
        let mut v = self
            .list_view
            .catalog
            .as_ref()
            .filter(|v| v.ticket.to_string() == key)
            .ok_or(EDIT)?
            .clone();
        let index = usize::try_from(arg).map_err(|_| INVALID_PAGE)?;
        match op {
            "list.catalog.search" if v.review.is_none() => {
                let query = keyword(value)?;
                v.page =
                    self.online(async |s| s.books(Section::Catalog, &query, None, PAGE).await)?;
                v.query = query;
                v.cursors.clear();
            }
            "list.catalog.next" | "list.catalog.previous" => {
                let next = op == "list.catalog.next";
                if let Some(i) = v.review {
                    let target = if next {
                        i + 1
                    } else {
                        i.checked_sub(1).ok_or(INVALID_PAGE)?
                    };
                    if target * PAGE >= v.chosen.len() {
                        return Err(INVALID_PAGE);
                    }
                    v.review = Some(target);
                } else {
                    if next {
                        v.cursors.push(v.page.next.clone().ok_or(INVALID_PAGE)?);
                    } else {
                        v.cursors.pop().ok_or(INVALID_PAGE)?;
                    }
                    v.page = self.online(async |s| {
                        s.books(
                            Section::Catalog,
                            &v.query,
                            v.cursors.last().map(String::as_str),
                            PAGE,
                        )
                        .await
                    })?;
                }
            }
            "list.catalog.toggle" => {
                if let Some(n) = v.review {
                    if index >= v.chosen.len() || index / PAGE != n {
                        return Err(EDIT);
                    }
                    v.chosen.remove(index);
                    v.review = (!v.chosen.is_empty()).then(|| n.min((v.chosen.len() - 1) / PAGE));
                } else {
                    let b = v
                        .page
                        .items
                        .get(index)
                        .filter(|b| !b.id.is_nil() && !v.present.contains(&b.id))
                        .ok_or(EDIT)?;
                    if let Some(i) = v.chosen.iter().position(|(id, _)| *id == b.id) {
                        v.chosen.remove(i);
                    } else {
                        if v.chosen.len() >= MAX {
                            return Err("每次最多添加 100 本专辑");
                        }
                        v.chosen.push((b.id, b.title.clone()));
                    }
                }
            }
            "list.catalog.review" if !v.chosen.is_empty() => v.review = Some(0),
            "list.catalog.back" => v.review = None,
            "list.catalog.clear" => {
                v.review = None;
                v.chosen.clear();
            }
            "list.catalog.save" if v.review.is_some() && !v.chosen.is_empty() => {
                let c = self.get_collection(v.list)?;
                if c.revision != v.revision {
                    return Err(EDIT);
                }
                let existing = existing_members(&c);
                let add: Vec<_> = v
                    .chosen
                    .iter()
                    .map(|&(item_id, _)| Member {
                        item_id,
                        track_id: None,
                    })
                    .filter(|m| !existing.contains(m))
                    .collect();
                if add.len() != v.chosen.len() {
                    return Err(EDIT);
                }
                self.online(async |s| {
                    s.edit_collection(v.list, v.revision, title(&c), &[], &add)
                        .await
                })
                .map_err(revision)?;
                self.list_view.catalog = None;
                let mut p = self.collection_view(
                    v.list,
                    Filter {
                        page: usize::MAX,
                        ..Default::default()
                    },
                )?;
                p.note = format!("已按选择顺序添加 {} 本专辑", add.len());
                return Ok(p);
            }
            _ => return Err(INVALID_PAGE),
        }
        self.draw_catalog(v)
    }
    fn draw_catalog(&mut self, mut v: Catalog) -> Result<Panel> {
        v.ticket = Uuid::new_v4();
        let review = v.review.is_some();
        let total = v.chosen.len();
        let editions = self.local_editions()?;
        let chosen: HashSet<_> = v.chosen.iter().map(|r| r.0).collect();
        let command = |label: &str, op: &str| Cmd::new(label, op).key(v.ticket);
        let mut reading = Reading {
            kind: "catalog",
            headline: format!("已选 {total} 本"),
            caption: format!("加入《{}》", v.name),
            empty: "未找到专辑",
            guidance: "试试书名或作者的部分文字，或按 Esc 清除搜索。",
            ..Default::default()
        };
        let mut p = Panel {
            title: if review {
                "核对所选"
            } else {
                "添加专辑"
            }
            .into(),
            note: if review {
                "将按下方顺序添加整本专辑，书单中已有的单集会保留。"
            } else {
                "搜索当前站点书库。翻页和换关键词时保留选择，确认后才会添加。"
            }
            .into(),
            ..Default::default()
        };
        let (previous, next) = if let Some(i) = v.review {
            p.actions.push(
                command("确认加入", "list.catalog.save")
                    .style("main", "playlist")
                    .confirm(&format!(
                        "按顺序将选中的 {total} 本专辑加入《{}》？",
                        v.name
                    )),
            );
            p.actions
                .push(command("继续选书", "list.catalog.back").style("side", "arrow-left"));
            reading.location = location(i, total.div_ceil(PAGE), total);
            for (index, (id, name)) in v.chosen.iter().enumerate().skip(i * PAGE).take(PAGE) {
                p.rows.push(Entry {
                    key: id.to_string(),
                    title: name.clone(),
                    info: "整本专辑".into(),
                    paper: Some(Paper {
                        number: format!("{:02}", index + 1),
                        cover: local_key(*id, &editions),
                        ..Default::default()
                    }),
                    actions: vec![
                        command("取消选择", "list.catalog.toggle")
                            .arg(index as i64)
                            .style("side", ""),
                    ],
                    ..Default::default()
                });
            }
            (i > 0, (i + 1) * PAGE < total)
        } else {
            reading.placeholder = "搜索站点书名或作者";
            reading.query = v.query.clone();
            reading.location = format!("第 {} 页", v.cursors.len() + 1);
            p.actions.push(
                command("搜索书库", "list.catalog.search")
                    .prompt("搜索站点书名或作者", &v.query)
                    .search(&v.query),
            );
            if total > 0 {
                p.actions
                    .push(command("核对所选", "list.catalog.review").style("main", "playlist"));
                p.actions
                    .push(command("清空选择", "list.catalog.clear").style("", ""));
            }
            for (index, b) in v.page.items.iter().enumerate() {
                let existing = v.present.contains(&b.id);
                let selected = chosen.contains(&b.id);
                let mut row = Entry {
                    key: b.id.to_string(),
                    title: b.title.clone(),
                    info: b.subtitle.clone(),
                    flags: selected.into(),
                    paper: Some(Paper {
                        badge: if existing { "已在书单" } else { "" }.into(),
                        cover: local_key(b.id, &editions),
                        online: b.cover.clone().map(|image| (b.id, image)),
                        ..Default::default()
                    }),
                    ..Default::default()
                };
                if !existing {
                    row.actions.push(
                        command(
                            if selected { "✓ 已选" } else { "选择" },
                            "list.catalog.toggle",
                        )
                        .arg(index as i64)
                        .style(if selected { "primary" } else { "side" }, ""),
                    );
                }
                p.rows.push(row);
            }
            (!v.cursors.is_empty(), v.page.next.is_some())
        };
        if previous {
            p.actions.push(command("上一页", "list.catalog.previous"));
        }
        if next {
            p.actions.push(command("下一页", "list.catalog.next"));
        }
        p.reading = Some(reading);
        self.list_view.catalog = Some(v);
        Ok(p)
    }
}
fn local_key(id: Uuid, editions: &std::collections::HashMap<Uuid, Uuid>) -> String {
    editions
        .get(&id)
        .map_or_else(String::new, |version| format!("{id}/{version}"))
}
