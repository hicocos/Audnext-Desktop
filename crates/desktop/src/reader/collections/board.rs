//! Browsing and searching an open list uses one account-bound snapshot.
//! Edits still reload the exact revision. Playing always rechecks membership.
use super::*;
use audnext_site::collections::Entry as Item;
use std::collections::{HashMap, HashSet};

pub(super) const PINS: &str = "collections.pinned";
const INDEX: [&str; 4] = ["全部", "置顶", "含选集", "空书单"];
const DETAIL: [&str; 4] = ["全部", "整本", "单集", "不可播"];

#[derive(Clone, Default)]
pub(super) struct Filter {
    pub query: String,
    pub tab: usize,
    pub page: usize,
    pub by_size: bool,
}
impl Filter {
    pub fn from_route(query: &str, state: i64) -> Result<Self> {
        let n = usize::try_from(state).map_err(|_| INVALID_PAGE)?;
        Ok(Self {
            query: keyword(query)?,
            tab: n % 4,
            by_size: n & 4 != 0,
            page: n / 8,
        })
    }
    fn state(&self) -> i64 {
        (self.page * 8 + usize::from(self.by_size) * 4 + self.tab) as i64
    }
    fn change(&mut self, op: &str, value: &str, arg: i64) -> Result<()> {
        match op {
            "list.search" => self.query = keyword(value)?,
            "list.filter" if (0..4).contains(&arg) => self.tab = arg as usize,
            "list.sort" => self.by_size = !self.by_size,
            "list.turn" if arg >= 0 && (arg as usize).abs_diff(self.page) == 1 => {
                self.page = arg as usize;
                return Ok(());
            }
            "list.reset" => {
                self.query.clear();
                self.tab = 0;
            }
            _ => return Err(INVALID_PAGE),
        }
        self.page = 0;
        Ok(())
    }
    fn controls(
        &mut self,
        p: &mut Panel,
        id: Uuid,
        tabs: [&str; 4],
        counts: [usize; 4],
        total: usize,
    ) {
        let pages = total.div_ceil(PAGE).max(1);
        self.page = self.page.min(pages - 1);
        let cmd = |label: &str, op: &str| Cmd::new(label, op).key(id);
        p.value = self.state();
        p.actions.push(
            cmd("搜索", "list.search")
                .prompt("输入关键词", &self.query)
                .search(&self.query),
        );
        for (i, label) in tabs.iter().enumerate() {
            p.actions.push(
                cmd(label, "list.filter")
                    .arg(i as i64)
                    .filter(self.tab == i, counts[i]),
            );
        }
        if self.tab != 0 || !self.query.is_empty() {
            p.actions
                .push(cmd("清除筛选", "list.reset").style("", "rotate-cw"));
        }
        if self.page > 0 {
            p.actions
                .push(cmd("上一页", "list.turn").arg(self.page as i64 - 1));
        }
        if self.page + 1 < pages {
            p.actions
                .push(cmd("下一页", "list.turn").arg(self.page as i64 + 1));
        }
        if let Some(view) = &mut p.reading {
            view.query = self.query.clone();
            view.location = location(self.page, pages, total);
        }
    }
}

#[derive(Default)]
pub(in crate::reader) struct ListView {
    ticket: Uuid,
    pub(super) index: Option<(Arc<Vec<Collection>>, bool)>,
    pub(super) current: Option<Arc<Collection>>,
    pub(super) filter: Filter,
    pub(super) catalog: Option<catalog::Catalog>,
}

pub(super) fn keyword(value: &str) -> Result<String> {
    let s = value.trim();
    if s.chars().count() > 120 || s.chars().any(char::is_control) {
        return Err("请输入 120 字以内的单行关键词");
    }
    Ok(s.to_string())
}
fn matches(item: &Item, query: &str) -> bool {
    query.is_empty()
        || item.title.to_lowercase().contains(query)
        || item
            .track
            .as_ref()
            .and_then(|t| t.label.as_deref())
            .is_some_and(|s| s.to_lowercase().contains(query))
}

type Editions = HashMap<Uuid, Uuid>;
fn local(item: &Item, editions: &Editions) -> Option<Uuid> {
    let version = editions.get(&item.item_id)?;
    item.media_version_id
        .is_none_or(|v| v == *version)
        .then_some(*version)
}
fn possible(item: &Item, offline: bool, editions: &Editions) -> bool {
    item.playing().is_some() && (!offline || local(item, editions).is_some())
}
fn cover(item: &Item, editions: &Editions) -> String {
    if item.playing().is_none() {
        return String::new();
    }
    local(item, editions).map_or_else(String::new, |v| format!("{}/{v}", item.item_id))
}
fn counts(c: &Collection) -> (usize, usize) {
    let tracks = c
        .items
        .iter()
        .filter(|e| e.source_track_id.is_some())
        .count();
    (c.items.len() - tracks, tracks)
}
fn totals(books: usize, tracks: usize) -> String {
    match (books, tracks) {
        (0, 0) => "还没有内容".into(),
        (_, 0) => format!("{books} 本专辑"),
        (0, _) => format!("{tracks} 集"),
        _ => format!("{books} 本整书  ·  {tracks} 集"),
    }
}
fn summary(c: &Collection) -> String {
    let mut seen = HashSet::new();
    let mut labels = c
        .items
        .iter()
        .filter(|r| seen.insert(r.item_id))
        .map(|r| r.title.as_str());
    let mut line = labels.by_ref().take(3).collect::<Vec<_>>().join("、");
    if labels.next().is_some() {
        line.push_str(" 等")
    }
    line
}
fn order(c: &Collection, offline: bool, editions: &Editions) -> (Order, Vec<Option<usize>>) {
    let mut targets = vec![];
    let rows = c
        .items
        .iter()
        .map(|entry| {
            if !possible(entry, offline, editions) {
                return None;
            }
            let at = targets.len();
            targets.push(Target {
                item: entry.item_id,
                title: entry.title.clone(),
                version: entry.media_version_id,
                track: entry.track.clone(),
            });
            Some(at)
        })
        .collect();
    (
        Order {
            origin: Origin::List(c.collection_id),
            targets,
            previous: false,
            next: None,
            visited: Default::default(),
        },
        rows,
    )
}
fn pin_action(c: &Collection, pinned: bool) -> Cmd {
    Cmd::new(
        if pinned {
            "取消置顶"
        } else {
            "置顶书单"
        },
        "list.pin",
    )
    .key(c.collection_id)
    .arg(i64::from(!pinned))
    .style("", if pinned { "pin-fill" } else { "pin" })
}
fn edit_actions(c: &Collection) -> [Cmd; 2] {
    let key = format!("{}/{}", c.collection_id, c.revision);
    [
        Cmd::new("重命名", "list.rename")
            .key(&key)
            .prompt("填写新的书单名称", title(c)),
        Cmd::new("删除书单", "list.delete")
            .key(key)
            .confirm(&format!(
                "删除书单《{}》？关联的专辑、收藏和已下载的音频都会保留。",
                title(c)
            )),
    ]
}
impl Reader {
    pub(super) fn pinned_lists(&self) -> Result<BTreeSet<Uuid>> {
        Ok(serde_json::from_str(&self.preference(PINS)?).unwrap_or_default())
    }
    pub(super) fn list_browse(
        &mut self,
        op: &str,
        key: &str,
        value: &str,
        arg: i64,
    ) -> Result<Panel> {
        let mut filter = self.list_view.filter.clone();
        let detail = self.list_view.current.clone();
        if op == "list.pin" {
            let id = id(key)?;
            if !(0..=1).contains(&arg)
                || !(detail.as_ref().is_some_and(|c| c.collection_id == id)
                    || self
                        .list_view
                        .index
                        .as_ref()
                        .is_some_and(|(lists, _)| lists.iter().any(|c| c.collection_id == id)))
            {
                return Err(EDIT);
            }
            let mut pinned = self.pinned_lists()?;
            if arg == 1 {
                pinned.insert(id);
            } else {
                pinned.remove(&id);
            }
            self.prefer(PINS, &serde_json::to_string(&pinned).map_err(|_| STORAGE)?)?;
            filter.page = 0;
        } else {
            if self.list_view.ticket.is_nil() || self.list_view.ticket.to_string() != key {
                return Err(EDIT);
            }
            filter.change(op, value, arg)?;
        }
        if let Some(c) = detail {
            return self.show_list(c, filter);
        }
        let (lists, choosing) = self.list_view.index.clone().ok_or(EDIT)?;
        self.show_lists(lists, choosing, filter)
    }
    pub(super) fn quick_list(&mut self, key: &str) -> Result<Panel> {
        let (id, revision) = list_key(key)?;
        let (lists, false) = self.list_view.index.as_ref().ok_or(EDIT)? else {
            return Err(EDIT);
        };
        let c = lists
            .iter()
            .find(|c| c.collection_id == id && c.revision == revision)
            .ok_or(EDIT)?;
        let (order, _) = order(c, self.offline, &self.local_editions()?);
        let token = self.sequence.prepare(order);
        self.start_order(&token.to_string(), 0)
    }
    pub(super) fn list_index(&mut self, choosing: bool, filter: Filter) -> Result<Panel> {
        let records = Arc::new(self.lists()?);
        self.show_lists(records, choosing, filter)
    }
    fn show_lists(
        &mut self,
        lists: Arc<Vec<Collection>>,
        choosing: bool,
        mut filter: Filter,
    ) -> Result<Panel> {
        let token = Uuid::new_v4();
        let pins = self.pinned_lists()?;
        let editions = self.local_editions()?;
        let pinned = |c: &Collection| pins.contains(&c.collection_id);
        let mut book_count = 0;
        let mut track_count = 0;
        let mut criteria = [0; 4];
        let word = filter.query.to_lowercase();
        let mut sorted = vec![];
        for c in lists.iter() {
            let (books, tracks) = counts(c);
            book_count += books;
            track_count += tracks;
            if !word.is_empty()
                && !title(c).to_lowercase().contains(&word)
                && !c.items.iter().any(|e| matches(e, &word))
            {
                continue;
            }
            let options = [true, pinned(c), tracks > 0, c.items.is_empty()];
            for (count, v) in criteria.iter_mut().zip(options) {
                *count += usize::from(v);
            }
            if options[filter.tab] {
                sorted.push((c, books, tracks));
            }
        }
        sorted.sort_by(|(a, ..), (b, ..)| {
            pinned(b)
                .cmp(&pinned(a))
                .then_with(|| {
                    if filter.by_size {
                        b.items.len().cmp(&a.items.len())
                    } else {
                        std::cmp::Ordering::Equal
                    }
                })
                .then_with(|| downloads::title_order(title(a), title(b)))
                .then_with(|| a.collection_id.cmp(&b.collection_id))
        });
        let mut reading = Reading {
            kind: if choosing { "choose" } else { "lists" },
            headline: format!("{} 份书单", lists.len()),
            caption: totals(book_count, track_count),
            placeholder: "搜索书单、书名或单集",
            empty: "没有匹配的书单",
            guidance: "换个关键词，或切换到「全部」。",
            ..Default::default()
        };
        if lists.is_empty() {
            reading.empty = if self.offline {
                "没有缓存的书单"
            } else {
                "新建第一份书单"
            };
            reading.guidance = if self.offline {
                "联网登录原账号并打开书单后，可以在这里离线查看。"
            } else if choosing {
                "点击「新建并加入」，保存已选内容。"
            } else {
                "可以从书库添加整本，也可以从专辑挑选几集。"
            };
        }
        let mut p = Panel {
            title: if choosing {
                "加入书单"
            } else {
                "我的书单"
            }
            .into(),
            note: if self.offline {
                "本机缓存  ·  连播会跳过未下载、版本不符或许可失效的内容。"
            } else {
                "搜索范围包括书单名称和其中的专辑、单集。置顶仅保存在本机。"
            }
            .into(),
            ..Default::default()
        };
        let mut chosen = Vec::new();
        let mut ticket = String::new();
        if choosing {
            let pick = self.picker.as_ref().ok_or(STALE)?;
            ticket = pick.ticket.to_string();
            chosen = self.add_members(&ticket)?;
            reading.headline = if pick.whole {
                "添加整本专辑".into()
            } else {
                format!("已选择 {} 集", chosen.len())
            };
            reading.caption = self.selected.as_ref().ok_or(STALE)?.album.title.clone();
            p.note = "只添加尚未收录的内容，整本和单集分别保留。".into();
            if !pick.whole {
                p.actions.push(
                    Cmd::new("返回选集", "list.page")
                        .key(&ticket)
                        .arg(pick.start as i64)
                        .style("side", "arrow-left"),
                );
            }
        }
        if !self.offline {
            p.actions.insert(
                0,
                Cmd::new(
                    if choosing {
                        "新建并加入"
                    } else {
                        "新建书单"
                    },
                    "list.create",
                )
                .key(&ticket)
                .prompt("填写书单名称，最多 100 个字符", "")
                .style("main", "square-pen"),
            );
            p.actions.push(
                Cmd::new("刷新", if choosing { "list.choose" } else { "lists" }).key(&ticket),
            );
        }
        p.reading = Some(reading);
        filter.controls(&mut p, token, INDEX, criteria, sorted.len());
        p.actions.push(
            Cmd::new(
                if filter.by_size {
                    "按名称"
                } else {
                    "按数量"
                },
                "list.sort",
            )
            .key(token)
            .style("utility", "arrow-up-down"),
        );
        for &(c, books, tracks) in sorted.iter().skip(filter.page * PAGE).take(PAGE) {
            let group = format!("{}/{}", c.collection_id, c.revision);
            let mut actions = vec![];
            let mut badge = if pinned(c) {
                "置顶".to_string()
            } else {
                String::new()
            };
            let mut info = totals(books, tracks);
            let available = c
                .items
                .iter()
                .filter(|v| possible(v, self.offline, &editions))
                .count();
            if choosing {
                let existing = existing_members(c);
                let add = chosen.iter().filter(|m| !existing.contains(m)).count();
                badge = if add == 0 {
                    "已加入".into()
                } else if add < chosen.len() {
                    format!("已有 {} 集", chosen.len() - add)
                } else {
                    String::new()
                };
                if add > 0 {
                    actions.push(
                        Cmd::new(
                            if chosen.len() > 1 {
                                format!("加入 {add} 集")
                            } else {
                                "加入书单".into()
                            }
                            .as_str(),
                            "list.append",
                        )
                        .key(format!("{group}:{ticket}"))
                        .style("primary", "playlist"),
                    );
                }
            } else {
                actions.push(
                    Cmd::new("查看书单", "list.view")
                        .key(c.collection_id)
                        .style("primary", "book-open"),
                );
                if available > 0 {
                    actions.push(
                        Cmd::new("从头连播", "list.play")
                            .key(group)
                            .style("quick", "play-fill"),
                    );
                }
                actions.push(pin_action(c, pinned(c)));
                if !self.offline {
                    actions.extend(edit_actions(c));
                }
                if self.offline && !c.items.is_empty() {
                    info.push_str(&format!("  ·  可播 {available} 项"));
                }
            }
            let art = c
                .items
                .iter()
                .find_map(|item| {
                    let key = cover(item, &editions);
                    (!key.is_empty()).then_some(key)
                })
                .unwrap_or_default();
            p.rows.push(Entry {
                key: c.collection_id.to_string(),
                title: title(c).into(),
                info,
                detail: if c.items.is_empty() {
                    if self.offline {
                        "登录原账号后可以添加专辑"
                    } else {
                        "打开书单即可添加专辑"
                    }
                    .into()
                } else {
                    summary(c)
                },
                paper: Some(Paper {
                    badge,
                    cover: art,
                    online: c
                        .items
                        .iter()
                        .filter(|e| e.playing().is_some())
                        .find_map(|e| Some((e.item_id, e.cover()?))),
                    ..Default::default()
                }),
                actions,
                ..Default::default()
            });
        }
        self.list_view = ListView {
            ticket: token,
            index: Some((lists, choosing)),
            filter,
            ..Default::default()
        };
        Ok(p)
    }

    pub(super) fn collection_view(&mut self, id: Uuid, filter: Filter) -> Result<Panel> {
        let list = Arc::new(self.get_collection(id)?);
        self.show_list(list, filter)
    }
    fn show_list(&mut self, c: Arc<Collection>, mut filter: Filter) -> Result<Panel> {
        let i = c.collection_id;
        let key = format!("{i}/{}", c.revision);
        let token = Uuid::new_v4();
        let editions = self.local_editions()?;
        let (order, indexes) = order(&c, self.offline, &editions);
        let available = order.targets.len();
        let (books, tracks) = counts(&c);
        let word = filter.query.to_lowercase();
        let mut criteria = [0; 4];
        let mut visible = vec![];
        let mut duration = 0i64;
        let mut known = 0;
        for (index, e) in c.items.iter().enumerate() {
            let is_track = e.source_track_id.is_some();
            let playable = indexes[index].is_some();
            if playable && let Some(ms) = length(e) {
                duration = duration.saturating_add(ms);
                known += 1;
            }
            if !matches(e, &word) && (index + 1).to_string() != word {
                continue;
            }
            let options = [true, !is_track, is_track, !playable];
            for (n, show) in criteria.iter_mut().zip(options) {
                *n += usize::from(show);
            }
            if options[filter.tab] {
                visible.push(index);
            }
        }
        let mut caption = totals(books, tracks);
        if known > 0 && known == available {
            caption.push_str(&format!("  ·  {}", library::duration(duration)));
        }
        let mut p = Panel {
            title: title(&c).into(),
            note: if self.offline {
                "离线书单  ·  只播放已下载且许可有效的版本。"
            } else if c.items.is_empty() {
                "可在这里从书库选书，也可以从专辑「更多」里选集。"
            } else {
                "连播按照原书单顺序进行。同一专辑的单集会一起移动。"
            }
            .into(),
            reading: Some(Reading {
                kind: "list",
                headline: format!("{} 项  ·  可播 {available} 项", c.items.len()),
                caption,
                placeholder: "搜索书名、单集或序号",
                empty: if c.items.is_empty() {
                    "这份书单还是空的"
                } else {
                    "没有匹配的内容"
                },
                guidance: if !c.items.is_empty() {
                    "换个关键词，或查看全部内容。"
                } else if self.offline {
                    "登录原账号后可以添加内容。"
                } else {
                    "点击「添加专辑」从书库选择。"
                },
                ..Default::default()
            }),
            ..Default::default()
        };
        let ticket = self.sequence.prepare(order);
        if available > 0 {
            p.actions.push(
                Cmd::new("全部连播", "order.start")
                    .key(ticket)
                    .style("main", "play-fill"),
            );
        }
        if !self.offline {
            p.actions.push(
                Cmd::new("添加专辑", "list.catalog")
                    .key(&key)
                    .style(if available > 0 { "side" } else { "main" }, "library"),
            );
        }
        filter.controls(&mut p, token, DETAIL, criteria, visible.len());
        if self.downloads.as_ref().is_some_and(|m| m.enabled) {
            let plan = download_plan(&c);
            if !plan.is_empty() {
                p.actions.push(Cmd::new("下载书单","list.download").key(download_key(&c,&plan))
                    .style("utility","download")
                    .confirm(&format!("将按顺序下载「{}」中最多 {} 本专辑。选集也会下载整本，已有任务会跳过。下载前逐本核对权限。确认加入队列吗？",title(&c),plan.len())));
            }
        }
        p.actions.push(Cmd::new("所有书单", "lists"));
        p.actions.push(Cmd::new("刷新", "list.reload").key(i));
        p.actions
            .push(pin_action(&c, self.pinned_lists()?.contains(&i)));
        if !self.offline {
            p.actions.extend(edit_actions(&c));
        }
        let members: Vec<_> = c.items.iter().map(Item::member).collect();
        let ranges = groups(&members);
        let reorder =
            !self.offline && filter.tab == 0 && filter.query.is_empty() && ranges.len() > 1;
        if reorder {
            p.note = "拖动左侧序号调整顺序，选集会整组移动。在「…」里可跨页指定位置。".into();
        }
        let current = self.playing.as_ref().map(|s| s.album.item_id);
        for &index in visible.iter().skip(filter.page * PAGE).take(PAGE) {
            let e = &c.items[index];
            let ready = indexes[index];
            let mut actions = vec![];
            if let Some(at) = ready {
                actions.push(
                    Cmd::new("从这里听", "order.start")
                        .key(ticket)
                        .arg(at as i64)
                        .style("primary", "play-fill"),
                );
                actions.push(
                    Cmd::new("打开专辑", "list.open")
                        .key(token)
                        .arg(index as i64)
                        .style("", "book-open"),
                );
            }
            if !self.offline {
                let group = ranges.partition_point(|r| r.end <= index);
                let range = &ranges[group];
                let unit = if range.len() > 1 { "整组" } else { "" };
                let command = |label: &str, op: &str| {
                    Cmd::new(&format!("{unit}{label}"), op)
                        .key(&key)
                        .arg(range.start as i64)
                };
                if reorder {
                    actions.push(
                        command("移到指定位置", "list.move")
                            .prompt(
                                &format!(
                                    "输入目标序号 1–{}。向前移到目标组前，向后移到目标组后。",
                                    members.len()
                                ),
                                "",
                            )
                            .style("move", "arrow-up-down"),
                    );
                }
                if group > 0 {
                    actions.push(command("上移", "list.up"));
                }
                if group + 1 < ranges.len() {
                    actions.push(command("下移", "list.down"));
                }
                if group > 1 {
                    actions.push(command("移到开头", "list.first"));
                }
                if group + 2 < ranges.len() {
                    actions.push(command("移到末尾", "list.last"));
                }
                let part = e
                    .track
                    .as_ref()
                    .map(track_label)
                    .map(|t| format!(" · {t}"))
                    .unwrap_or_default();
                actions.push(
                    Cmd::new("移出书单", "list.remove")
                        .key(&key)
                        .arg(index as i64)
                        .confirm(&format!(
                            "将「{}{part}」从《{}》移除？收藏、书签和下载都会保留。",
                            e.title,
                            title(&c)
                        )),
                );
            }
            let downloaded = local(e, &editions).is_some();
            let status = if ready.is_none() {
                if e.track_current == Some(false) {
                    "音轨已变更"
                } else if self.offline && !downloaded {
                    "本机不可播"
                } else {
                    "暂不可播"
                }
            } else if current == Some(e.item_id) && e.track.is_none() {
                "当前专辑"
            } else if downloaded {
                "可离线"
            } else {
                ""
            };
            let mut info = e.track.as_ref().map(track_label).unwrap_or_else(|| {
                if e.source_track_id.is_some() {
                    "单集".into()
                } else {
                    "整本专辑".into()
                }
            });
            if let Some(ms) = length(e) {
                info.push_str(&format!("  ·  {}", clock(ms)));
            }
            p.rows.push(Entry {
                title: e.title.clone(),
                info,
                actions,
                key: e.item_id.to_string(),
                paper: Some(Paper {
                    number: format!("{:02}", index + 1),
                    badge: status.into(),
                    warning: ready.is_none(),
                    cover: cover(e, &editions),
                    online: e
                        .playing()
                        .and_then(|_| e.cover())
                        .map(|image| (e.item_id, image)),
                    ..Default::default()
                }),
                ..Default::default()
            });
        }
        self.list_view = ListView {
            ticket: token,
            current: Some(c),
            filter,
            ..Default::default()
        };
        Ok(p)
    }
    pub(super) fn open_list_item(&mut self, key: &str, index: i64) -> Result<Panel> {
        if self.list_view.ticket.to_string() != key {
            return Err(EDIT);
        }
        let snapshot = self.list_view.current.as_ref().ok_or(EDIT)?;
        let row = snapshot
            .items
            .get(usize::try_from(index).map_err(|_| EDIT)?)
            .ok_or(EDIT)?;
        let item = row.item_id;
        if !possible(row, self.offline, &self.local_editions()?) {
            return Err(EDIT);
        }
        self.discovery.next = Some(item);
        Ok(Panel {
            navigate: "detail".into(),
            next: item.to_string(),
            ..Default::default()
        })
    }
}
pub(super) fn existing_members(c: &Collection) -> HashSet<Member> {
    c.items
        .iter()
        .flat_map(|e| [Some(e.member()), e.playing()])
        .flatten()
        .collect()
}

fn length(e: &Item) -> Option<i64> {
    e.track
        .as_ref()
        .map(|t| t.duration_ms)
        .or_else(|| e.preview.as_ref()?.duration_ms)
        .filter(|n| *n > 0)
}
