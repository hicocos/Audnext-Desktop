//! Cross-album access to bookmarks already present on this device.
//! Actions refer to a short-lived view and the exact note revision shown.
use super::{
    bookmarks::stamp,
    library::clock,
    panels::{Command as Cmd, Entry, Panel, Paper, Reading, location},
    *,
};
use crate::notes::{
    CHANGED, Store,
    index::{Filter, PAGE, Results},
};
use std::fmt::Write as _;

pub(super) struct Notebook {
    filter: Filter,
    ticket: Uuid,
    visible: Vec<(Uuid, Uuid, Uuid)>,
    selectable: Vec<Uuid>,
    signature: [u8; 32],
    books: Vec<Uuid>,
}

impl Reader {
    // Reopen only the read filter, never a note payload, pending export or a
    // revision-bound selection. The page is clamped after each fresh read.
    pub(super) fn notebook_location(&self) -> Option<(String, i64)> {
        let f = &self.notebook.as_ref()?.filter;
        Some((
            f.book.map(|id| id.to_string()).unwrap_or_default(),
            f.page as i64 * 8
                + i64::from(f.grouped) * 4
                + if f.conflicts { 2 } else { i64::from(f.pending) },
        ))
    }

    // Missing labels never prevent the album from opening or the note syncing.
    pub(super) fn label_bookmarks(&self) {
        if let (Some(s), Some(selected), Some(edition)) =
            (&self.sync, &self.selected, &self.edition)
        {
            let _ = Store(s.database()).label_notes(
                selected.album.item_id,
                &selected.album.title,
                &edition.layout,
            );
        }
    }
    fn export_notebook(&mut self, results: Results, shown: [u8; 32]) -> Result<Panel> {
        let count = results.text_count;
        if count == 0 || results.signature != shown {
            return Err(CHANGED);
        }
        let mut content = zeroize::Zeroizing::new(format!("听书笔记  ·  {count} 条\n"));
        for row in results.rows {
            let n = &row.note;
            let text = n.text.as_deref().ok_or(CHANGED)?;
            let _ = writeln!(
                &mut *content,
                "\n《{}》  ·  {}  {}\n{}\n{text}",
                row.title,
                clock(n.point.book_ms),
                row.chapter,
                stamp(n)
            );
            if content.len() > 16 * 1024 * 1024 {
                return Err("笔记过多，请按书籍或关键词筛选后导出");
            }
        }
        let bytes = zeroize::Zeroizing::new(std::mem::take(&mut *content).into_bytes());
        Ok(self.choose_export(
            bytes,
            super::export::Format::Notes,
            format!("已导出 {count} 条笔记"),
        ))
    }
    pub(super) fn notebook_panel(
        &mut self,
        op: &str,
        key: &str,
        value: &str,
        arg: i64,
    ) -> Result<Panel> {
        let store = Store(self.sync.as_ref().ok_or(SIGN_IN)?.database());
        let mut f = Filter::default();
        let mut notice = String::new();
        if matches!(
            op,
            "notebook.books" | "notebook.books.search" | "notebook.books.page"
        ) {
            return self.book_filter(op, key, value, arg);
        }
        if op == "notebook.restore" {
            let state = usize::try_from(arg).map_err(|_| INVALID_PAGE)?;
            if state % 4 == 3 || value.chars().count() > 120 || value.chars().any(char::is_control)
            {
                return Err(INVALID_PAGE);
            }
            f.book = if key.is_empty() {
                None
            } else {
                Some(library::id(key)?)
            };
            f.query = value.trim().to_string();
            f.pending = state % 4 == 1;
            f.conflicts = state % 4 == 2;
            f.grouped = state & 4 != 0;
            f.page = state / 8;
        } else if op == "notebook.problems" {
            f.pending = true;
        } else if op != "notebook" {
            let view = self
                .notebook
                .as_ref()
                .filter(|view| view.ticket.to_string() == key)
                .ok_or(CHANGED)?;
            f = view.filter.clone();
            let page = f.page;
            f.page = 0;
            match op {
                "notebook.refresh" => {
                    self.review = None;
                    f.page = page;
                }
                "notebook.marks.local" | "notebook.marks.server" | "notebook.marks.both"
                    if f.picked.is_none() && !self.offline =>
                {
                    let shown = self
                        .review
                        .take()
                        .filter(|s| {
                            s.key.to_string() == value
                                && view
                                    .visible
                                    .contains(&(s.note.item, s.note.id, s.note.token))
                        })
                        .ok_or(CHANGED)?;
                    let choice = op.strip_prefix("notebook.").ok_or(CHANGED)?;
                    self.online(async |s| store.resolve(s, &shown, choice).await)?;
                    let _ = self.sync.as_ref().ok_or(SIGN_IN)?.action(0, 0);
                    notice = "已按选择处理书签".into();
                    f.page = page;
                }
                "notebook.books.pick" if f.picked.is_none() => {
                    f.book = Some(
                        *view
                            .books
                            .get(usize::try_from(arg).map_err(|_| CHANGED)?)
                            .ok_or(CHANGED)?,
                    );
                }
                "notebook.select" => {
                    f.picked = Some(Default::default());
                    f.page = page
                }
                "notebook.cancel" => {
                    f.picked = None;
                    f.page = page
                }
                "notebook.toggle" | "notebook.pick" | "notebook.clear" => {
                    f.page = page;
                    let picks = f.picked.as_mut().ok_or(CHANGED)?;
                    match op {
                        "notebook.pick" => picks.extend(view.selectable.iter().copied()),
                        "notebook.clear" => picks.clear(),
                        _ => {
                            let i = usize::try_from(arg).map_err(|_| CHANGED)?;
                            let token = view.visible.get(i).ok_or(CHANGED)?.2;
                            if !view.selectable.contains(&token) {
                                return Err(CHANGED);
                            }
                            if !picks.remove(&token) {
                                picks.insert(token);
                            }
                        }
                    }
                }
                _ if f.picked.is_some() && !matches!(op, "notebook.page" | "notebook.export") => {
                    return Err(CHANGED);
                }
                "notebook.search" => {
                    if value.trim().chars().count() > 120
                        || value.trim().chars().any(char::is_control)
                    {
                        return Err("搜索内容最多 120 个字符");
                    }
                    f.query = value.trim().to_owned();
                }
                "notebook.reset" => f = Filter::default(),
                "notebook.page" => {
                    let to = usize::try_from(arg).map_err(|_| INVALID_PAGE)?;
                    if to.abs_diff(page) != 1 {
                        return Err(INVALID_PAGE);
                    }
                    f.page = to;
                }
                "notebook.group" => f.grouped = !f.grouped,
                "notebook.pending" => {
                    f.pending = !f.pending;
                    f.conflicts = false;
                }
                "notebook.status" if (0..=2).contains(&arg) => {
                    f.pending = arg == 1;
                    f.conflicts = arg == 2;
                }
                "notebook.all" => f.book = None,
                "notebook.export" => {
                    let signature = view.signature;
                    return self.export_notebook(store.index(&f, true)?, signature);
                }
                "notebook.edit" | "notebook.delete" | "notebook.book" | "notebook.open"
                | "notebook.play" | "notebook.copy" | "notebook.review" => {
                    let row = usize::try_from(arg).map_err(|_| CHANGED)?;
                    let &(item, id, token) = view.visible.get(row).ok_or(CHANGED)?;
                    let n = store.get(item, id)?;
                    n.verify(token)?;
                    match op {
                        "notebook.book" => f.book = Some(item),
                        "notebook.review" if !self.offline => {
                            return self.compare_note(&store, item, id, token, Some(view.ticket));
                        }
                        "notebook.copy" => {
                            return Ok(Panel {
                                navigate: "copy".into(),
                                note: n.text.ok_or(CHANGED)?,
                                ..Default::default()
                            });
                        }
                        "notebook.open" => {
                            self.discovery.next = Some(item);
                            return Ok(Panel {
                                navigate: "detail".into(),
                                next: item.to_string(),
                                ..Default::default()
                            });
                        }
                        "notebook.play" if n.text.is_some() => {
                            return self.play_saved(
                                item,
                                n.point.media_version_id,
                                n.point.book_ms,
                                Some(n.point),
                            );
                        }
                        "notebook.edit" | "notebook.delete" => {
                            let edit = op == "notebook.edit";
                            store.change(
                                item,
                                id,
                                token,
                                edit.then(|| value.trim().to_string()),
                            )?;
                            if !self.offline {
                                let _ = self.sync.as_ref().ok_or(SIGN_IN)?.action(0, 0);
                            }
                            notice = if edit {
                                "已更新备注"
                            } else {
                                "已删除书签"
                            }
                            .into();
                            f.page = page;
                        }
                        _ => return Err(INVALID_PAGE),
                    }
                }
                _ => return Err(INVALID_PAGE),
            }
        }
        let mut result = store.index(&f, false)?;
        let pages = result.total.div_ceil(PAGE).max(1);
        if f.page >= pages {
            f.page = pages - 1;
            result = store.index(&f, false)?;
        }
        if f.picked
            .as_ref()
            .is_some_and(|p| p.len() != result.retained.len())
        {
            notice = "有笔记已变化，请重新勾选".into();
            f.picked = Some(std::mem::take(&mut result.retained));
        }
        let mut view = Notebook {
            filter: f.clone(),
            ticket: Uuid::new_v4(),
            visible: vec![],
            selectable: vec![],
            signature: result.signature,
            books: vec![],
        };
        let cmd = |label: &str, action: &str| Cmd::new(label, action).key(view.ticket);
        let local = self.local_editions()?;
        let scoped = f.book.is_some();
        let title = f.book.and_then(|id| {
            result.rows.first().map(|r| r.title.clone()).or_else(|| {
                store
                    .marked_books()
                    .ok()?
                    .into_iter()
                    .find(|r| r.item == id)
                    .map(|r| r.title)
            })
        });
        let filtered = scoped || f.pending || f.conflicts || !f.query.is_empty();
        let mut heading = format!("{} 条书签", result.total);
        let mut caption = title.unwrap_or_else(|| format!("来自 {} 本专辑", result.books));
        let mut p = Panel {
            title: "全部书签与笔记".into(),
            ..Default::default()
        };
        let mut hint = "搜索书名、章节或备注";
        if let Some(picked) = &f.picked {
            hint = "";
            heading = format!("已选 {} 条", picked.len());
            caption = "按当前顺序导出为 TXT".into();
            if notice.is_empty() {
                notice = format!("{heading}  ·  可以跨页选择。确认导出前请核对条数。");
            }
            p.actions
                .push(cmd("选中本页", "notebook.pick").style("utility", "list"));
            p.actions
                .push(cmd("清空选择", "notebook.clear").style("utility", ""));
            p.actions
                .push(cmd("退出多选", "notebook.cancel").style("side", ""));
        } else {
            p.actions.push(
                cmd("搜索", "notebook.search")
                    .prompt("书名、章节或备注", &f.query)
                    .search(&f.query),
            );
            let status = if f.conflicts {
                2
            } else {
                usize::from(f.pending)
            };
            for (i, label) in ["全部", "待处理", "需核对"].iter().enumerate() {
                p.actions.push(
                    cmd(label, "notebook.status")
                        .arg(i as i64)
                        .filter(status == i, result.counts[i]),
                );
            }
            p.actions.push(
                cmd(
                    if scoped {
                        "切换书籍"
                    } else {
                        "按书筛选"
                    },
                    "notebook.books",
                )
                .style("utility", "filter"),
            );
            p.actions.push(
                cmd(
                    if f.grouped {
                        "按最近更新"
                    } else {
                        "按书名与位置"
                    },
                    "notebook.group",
                )
                .style("utility", "arrow-up-down"),
            );
            if scoped {
                p.actions.push(cmd("所有书目", "notebook.all"));
            }
            if filtered {
                p.actions
                    .push(cmd("清除筛选", "notebook.reset").style("", "rotate-cw"));
            }
            // Older builds still expose the single pending toggle.
            p.actions.push(
                cmd(
                    if f.pending {
                        "显示所有状态"
                    } else {
                        "仅待处理"
                    },
                    "notebook.pending",
                )
                .style("legacy", ""),
            );
            p.actions.push(cmd("刷新", "notebook.refresh"));
            if result.text_count > 0 {
                p.actions
                    .push(cmd("多选", "notebook.select").style("side", "list"));
            }
            if notice.is_empty() {
                notice = if self.offline {
                    "离线模式  ·  仅能回听已下载且许可有效的音频。"
                } else {
                    "这里显示本机书签。打开专辑的书签页，可同步该书的其他记录。"
                }
                .into();
            }
            if !scoped {
                caption.push_str(if f.grouped {
                    "  ·  按书名与位置"
                } else {
                    "  ·  最近更新"
                });
            }
        }
        if result.text_count > 0 {
            let (label, scope) = if f.picked.is_some() {
                ("导出所选", "勾选的")
            } else {
                ("导出笔记", "符合筛选的全部")
            };
            p.actions.push(cmd(label,"notebook.export").style("main","download").confirm(&format!(
                "按当前排列导出{scope} {} 条笔记，包含未同步的本机编辑。请妥善保管明文 TXT 文件。",result.text_count)));
        }
        if f.page > 0 {
            p.actions
                .push(cmd("上一页", "notebook.page").arg(f.page as i64 - 1));
        }
        if f.page + 1 < pages {
            p.actions
                .push(cmd("下一页", "notebook.page").arg(f.page as i64 + 1));
        }
        p.note = notice;
        p.reading = Some(Reading {
            kind: if f.picked.is_some() {
                "select"
            } else {
                "notebook"
            },
            headline: heading,
            caption,
            query: f.query.clone(),
            placeholder: hint,
            location: location(f.page, pages, result.total),
            empty: if filtered {
                "没有匹配的书签"
            } else {
                "还没有书签"
            },
            guidance: if filtered {
                "更换关键词，或清除筛选后再试。"
            } else {
                "在播放器点书签图标，记下想再听的位置。"
            },
        });
        for (index, row) in result.rows.into_iter().enumerate() {
            let n = row.note;
            let action = |label: &str, op: &str| cmd(label, op).arg(index as i64);
            let mut actions = vec![];
            let time = clock(n.point.book_ms);
            let automatic = !row.chapter.is_empty()
                && n.text.as_deref() == Some(&format!("{} · {time}", row.chapter));
            let mut info = vec![time.clone()];
            if !row.chapter.is_empty() {
                info.push(row.chapter);
            }
            info.push(stamp(&n));
            let edition = local.get(&n.item);
            let downloaded = edition == Some(&n.point.media_version_id);
            let available = !self.offline || downloaded;
            if n.text.is_some() && available {
                actions.push(action("从这里听", "notebook.play"));
            }
            if !self.offline || edition.is_some() {
                actions.push(action("打开专辑", "notebook.open"));
            }
            if !scoped {
                actions.push(action("只看本书", "notebook.book").style("", "filter"));
            }
            let mut badge = if self.offline && !available {
                "本机不可播"
            } else if downloaded {
                "可离线"
            } else {
                ""
            };
            if n.error.is_some() {
                badge = "需核对";
                if self.offline {
                    info.push("登录原账号后核对".into());
                } else {
                    actions.push(action("核对两边", "notebook.review").style("side", ""));
                }
            } else if let Some(text) = n.text.as_deref() {
                if n.dirty() {
                    if available {
                        badge = "待同步";
                    } else {
                        info.push("待同步".into());
                    }
                }
                actions.push(
                    action("编辑备注", "notebook.edit")
                        .prompt(&format!("《{}》  ·  {time}", row.title), text)
                        .style("quick", "square-pen"),
                );
                actions.push(action("复制备注", "notebook.copy"));
                actions.push(action("删除", "notebook.delete").confirm(&format!(
                    "删除《{}》{time} 的这条书签？离线时会在下次联网后同步删除。",
                    row.title
                )));
            }
            let checked = f.picked.as_ref().is_some_and(|v| v.contains(&n.token));
            if f.picked.is_some() {
                actions.clear();
                if n.text.is_some() {
                    view.selectable.push(n.token);
                    actions.push(
                        action(if checked { "✓ 已选" } else { "选择" }, "notebook.toggle")
                            .style(if checked { "primary" } else { "side" }, ""),
                    );
                }
            }
            view.visible.push((n.item, n.id, n.token));
            p.rows.push(Entry {
                key: n.item.to_string(),
                title: row.title,
                flags: i32::from(checked),
                at: n.point.book_ms,
                paper: Some(Paper {
                    badge: badge.into(),
                    warning: n.error.is_some() || !available,
                    cover: if downloaded {
                        format!("{}/{}", n.item, n.point.media_version_id)
                    } else {
                        String::new()
                    },
                    number: time,
                    ..Default::default()
                }),
                emblem: if checked { "bookmark-fill" } else { "bookmark" },
                info: info.join("  ·  "),
                detail: if automatic {
                    String::new()
                } else {
                    n.text.unwrap_or_else(|| "本机已删除".into())
                },
                actions,
                ..Default::default()
            });
        }
        self.notebook = Some(view);
        Ok(p)
    }

    fn book_filter(&mut self, op: &str, key: &str, value: &str, arg: i64) -> Result<Panel> {
        let view = self
            .notebook
            .as_ref()
            .filter(|v| v.ticket.to_string() == key && v.filter.picked.is_none())
            .ok_or(CHANGED)?;
        let store = Store(self.sync.as_ref().ok_or(SIGN_IN)?.database());
        let mut books = store.marked_books()?;
        let now = self.playing.as_ref().map(|a| a.album.item_id);
        let q = value.trim();
        if q.chars().count() > 120 || q.chars().any(char::is_control) {
            return Err("搜索内容最多 120 个字符");
        }
        let word = q.to_lowercase();
        books.retain(|b| b.title.to_lowercase().contains(&word));
        books.sort_by_key(|b| (now != Some(b.item), view.filter.book != Some(b.item)));
        let pages = books.len().div_ceil(PAGE).max(1);
        let page = if op == "notebook.books.page" {
            usize::try_from(arg)
                .map_err(|_| INVALID_PAGE)?
                .min(pages - 1)
        } else {
            0
        };
        let ticket = Uuid::new_v4();
        let cmd = |label: &str, action: &str| Cmd::new(label, action).key(ticket);
        let mut p = Panel {
            title: "按书筛选".into(),
            note: "选择一本书查看书签。搜索词和同步状态筛选会保留。".into(),
            reading: Some(Reading {
                kind: "books",
                headline: format!("{} 本专辑", books.len()),
                caption: format!("共 {} 条书签", books.iter().map(|b| b.count).sum::<usize>()),
                location: location(page, pages, books.len()),
                placeholder: "搜索本机书名",
                query: q.into(),
                empty: "没有匹配的书籍",
                guidance: "试试其他书名，或回到全部书签。",
            }),
            actions: vec![
                cmd("搜索书名", "notebook.books.search")
                    .prompt("搜索有书签的专辑", q)
                    .search(q),
                cmd("全部书籍", "notebook.all").style("main", "library"),
                cmd("返回", "notebook.refresh").style("side", "arrow-left"),
            ],
            ..Default::default()
        };
        for (name, to) in [("上一页", page.checked_sub(1)), ("下一页", Some(page + 1))] {
            if let Some(index) = to.filter(|n| *n < pages) {
                let mut action = cmd(name, "notebook.books.page").arg(index as i64);
                action.value = q.to_string();
                p.actions.push(action);
            }
        }
        let local = self.local_editions()?;
        let mut ids = vec![];
        for b in books.into_iter().skip(page * PAGE).take(PAGE) {
            let selected = view.filter.book == Some(b.item);
            let mut info = format!("{} 条书签", b.count);
            if b.pending > 0 {
                info.push_str(&format!("  ·  {} 条待处理", b.pending));
            }
            p.rows.push(Entry {
                key: b.item.to_string(),
                title: b.title,
                info,
                flags: selected.into(),
                paper: Some(Paper {
                    badge: if now == Some(b.item) {
                        "当前收听"
                    } else {
                        ""
                    }
                    .into(),
                    cover: local
                        .get(&b.item)
                        .map_or_else(String::new, |v| format!("{}/{v}", b.item)),
                    ..Default::default()
                }),
                actions: vec![
                    cmd(
                        if selected {
                            "✓ 已选"
                        } else {
                            "查看书签"
                        },
                        "notebook.books.pick",
                    )
                    .arg(ids.len() as i64)
                    .style(if selected { "primary" } else { "side" }, "bookmark"),
                ],
                ..Default::default()
            });
            ids.push(b.item);
        }
        let view = self.notebook.as_mut().ok_or(CHANGED)?;
        view.ticket = ticket;
        view.books = ids;
        Ok(p)
    }
}
