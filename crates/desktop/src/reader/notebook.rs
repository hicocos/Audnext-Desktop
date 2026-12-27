//! Cross-album access to bookmarks already present on this device.
//! Actions refer to a short-lived view and the exact note revision shown.
use super::{
    bookmarks::stamp,
    library::clock,
    panels::{Command as Cmd, Entry, Panel},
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
}

impl Reader {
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
        if op == "notebook.problems" {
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
                "notebook.refresh" => f.page = page,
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
                    if value.trim().chars().count() > 120 {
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
                "notebook.pending" => f.pending = !f.pending,
                "notebook.all" => f.book = None,
                "notebook.export" => {
                    let signature = view.signature;
                    return self.export_notebook(store.index(&f, true)?, signature);
                }
                "notebook.edit" | "notebook.delete" | "notebook.book" | "notebook.open"
                | "notebook.play" => {
                    let row = usize::try_from(arg).map_err(|_| CHANGED)?;
                    let &(item, id, token) = view.visible.get(row).ok_or(CHANGED)?;
                    let n = store.get(item, id)?;
                    n.verify(token)?;
                    match op {
                        "notebook.book" => f.book = Some(item),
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
        };
        let cmd = |label: &str, action: &str| Cmd::new(label, action).key(view.ticket);
        let mut p = Panel {
            title: "全部书签与笔记".into(),
            actions: vec![
                cmd("搜索", "notebook.search").prompt("书名、章节或备注，留空取消搜索", &f.query),
                cmd(
                    if f.grouped {
                        "按最近更新"
                    } else {
                        "按书名与位置"
                    },
                    "notebook.group",
                ),
                cmd(
                    if f.pending {
                        "显示所有状态"
                    } else {
                        "仅待处理"
                    },
                    "notebook.pending",
                ),
                cmd("刷新", "notebook.refresh"),
            ],
            ..Default::default()
        };
        let mut hints = vec![];
        if !notice.is_empty() {
            hints.push(notice)
        }
        if f.book.is_some() {
            p.actions.push(cmd("所有书目", "notebook.all"));
            hints.push(
                result
                    .rows
                    .first()
                    .map_or_else(|| "已限定单本".into(), |r| format!("《{}》", r.title)),
            );
        }
        if !f.query.is_empty() {
            hints.push(format!("搜索「{}」", f.query))
        }
        if f.pending {
            hints.push("待同步或需核对".into())
        }
        if f.book.is_some() || !f.query.is_empty() || f.pending {
            p.actions.push(cmd("清除筛选", "notebook.reset"));
        }
        if let Some(picked) = &f.picked {
            hints.push(format!("已选 {} 条", picked.len()));
            p.actions = vec![
                cmd("选中本页", "notebook.pick"),
                cmd("清空选择", "notebook.clear"),
                cmd("退出多选", "notebook.cancel"),
            ];
        } else if result.text_count > 0 {
            p.actions.push(cmd("多选导出", "notebook.select"))
        }
        if result.text_count > 0 {
            let (label, scope) = if f.picked.is_some() {
                ("导出所选", "勾选的")
            } else {
                ("导出笔记", "符合筛选的全部")
            };
            p.actions
                .push(cmd(label, "notebook.export").confirm(&format!(
                "按当前排列导出{scope} {} 条笔记，包含未同步的本机编辑。请妥善保管明文 TXT 文件。",
                result.text_count
            )));
        }
        hints.push(
            if f.grouped {
                "按书名与位置"
            } else {
                "最近更新"
            }
            .into(),
        );
        hints.push(format!("共 {} 条", result.total));
        if pages > 1 {
            hints.push(format!("第 {} / {pages} 页", f.page + 1));
            if f.page > 0 {
                p.actions
                    .push(cmd("上一页", "notebook.page").arg(f.page as i64 - 1))
            }
            if f.page + 1 < pages {
                p.actions
                    .push(cmd("下一页", "notebook.page").arg(f.page as i64 + 1))
            }
        }
        let unnamed = result.rows.iter().any(|r| r.title == "未记录书名");
        for (index, row) in result.rows.into_iter().enumerate() {
            let n = row.note;
            let action = |label: &str, op: &str| cmd(label, op).arg(index as i64);
            let mut actions = vec![];
            let mut info = vec![clock(n.point.book_ms)];
            if !row.chapter.is_empty() {
                info.push(row.chapter)
            }
            info.push(stamp(&n));
            if n.text.is_some() {
                actions.push(action("从这里听", "notebook.play"))
            }
            actions.push(action("打开专辑", "notebook.open"));
            if f.book.is_none() {
                actions.push(action("只看本书", "notebook.book"))
            }
            if n.error.is_some() {
                info.push("需核对，请打开专辑的书签与笔记处理".into());
            } else if let Some(text) = n.text.as_deref() {
                if n.dirty() {
                    info.push("待同步".into())
                }
                actions.push(
                    action("编辑备注", "notebook.edit").prompt("输入 1 至 2048 个字符", text),
                );
                actions.push(action("删除", "notebook.delete").confirm(&format!(
                    "删除《{}》{} 的这条书签？离线时会在下次联网后同步删除。",
                    row.title,
                    clock(n.point.book_ms)
                )));
            }
            let checked = f.picked.as_ref().is_some_and(|p| p.contains(&n.token));
            if f.picked.is_some() {
                actions.clear();
                if n.text.is_some() {
                    view.selectable.push(n.token);
                    actions.push(action(
                        if checked { "取消选择" } else { "选择" },
                        "notebook.toggle",
                    ));
                }
            }
            view.visible.push((n.item, n.id, n.token));
            p.rows.push(Entry {
                emblem: if checked { "bookmark-fill" } else { "bookmark" },
                title: if checked {
                    format!("✓  {}", row.title)
                } else {
                    row.title
                },
                flags: i32::from(checked),
                info: info.join("  ·  "),
                detail: n.text.unwrap_or_else(|| "本机已删除".into()),
                actions,
                ..Default::default()
            });
        }
        hints.push(
            if self.offline {
                "离线模式，仅可回听已下载的音频"
            } else {
                "收录本机已同步或编辑的书签，打开专辑的书签页可同步更多"
            }
            .into(),
        );
        if unnamed {
            hints.push("打开对应专辑后可补充书名和章节".into())
        }
        p.note = hints.join("  ·  ");
        self.notebook = Some(view);
        Ok(p)
    }
}
