//! Named lists use optimistic revisions. Existing entries are edited by
//! source_track_id, but playback resolves the current timeline independently.
use super::{
    library::{STALE, clock, id, revision, track_label},
    panels::{Command as Cmd, Entry, Panel},
    sequence::{Order, Origin, Target},
    *,
};
use audnext_site::collections::{Collection, Member};
use std::collections::BTreeSet;

const PAGE: usize = 24;
const LISTS: &str = "collections.cache";
const EDIT: &str = "书单已更新，请重新打开后核对";
pub(super) struct Picker {
    ticket: Uuid,
    album: String,
    query: String,
    chosen: BTreeSet<usize>,
    whole: bool,
}
fn nav(p: &mut Panel, op: &str, key: &str, start: usize, total: usize) {
    if start >= PAGE {
        p.actions
            .push(Cmd::new("上一页", op).key(key).arg((start - PAGE) as i64));
    }
    if start.saturating_add(PAGE) < total {
        p.actions
            .push(Cmd::new("下一页", op).key(key).arg((start + PAGE) as i64));
    }
}
fn title(c: &Collection) -> &str {
    c.name.as_deref().unwrap_or("未命名书单")
}
fn download_plan(c: &Collection) -> Vec<downloads::tasks::Plan<'_>> {
    let mut seen = BTreeSet::new();
    c.items
        .iter()
        .filter(|v| {
            v.track_current != Some(false)
                && (v.source_track_id.is_none() || v.media_version_id.is_some())
                && v.preview.as_ref().is_none_or(|a| a.playable)
                && seen.insert(v.item_id)
        })
        .map(|v| (v.item_id, v.media_version_id, v.title.as_str()))
        .collect()
}
fn download_key(c: &Collection, plan: &[downloads::tasks::Plan<'_>]) -> String {
    let data = serde_json::to_vec(plan).unwrap_or_default();
    let stamp: String = digest(&SHA256, &data)
        .as_ref()
        .iter()
        .map(|v| format!("{v:02x}"))
        .collect();
    format!("{}/{}/{}", c.collection_id, c.revision, stamp)
}
fn list_key(k: &str) -> Result<(Uuid, i64)> {
    let (i, v) = k.split_once('/').ok_or(EDIT)?;
    Ok((id(i)?, v.parse().map_err(|_| EDIT)?))
}
fn groups(entries: &[Member]) -> Vec<std::ops::Range<usize>> {
    let mut ranges = Vec::new();
    let mut i = 0;
    while i < entries.len() {
        let start = i;
        i += 1;
        if entries[start].track_id.is_some() {
            while i < entries.len()
                && entries[i].track_id.is_some()
                && entries[i].item_id == entries[start].item_id
            {
                i += 1
            }
        }
        ranges.push(start..i);
    }
    ranges
}

impl Reader {
    fn list_cache(&self) -> Vec<Collection> {
        self.preference(LISTS)
            .ok()
            .and_then(|json| serde_json::from_str(&json).ok())
            .unwrap_or_default()
    }
    fn cache_lists(&self, lists: &[Collection]) {
        if let Ok(json) = serde_json::to_string(lists)
            && json.len() <= 8 * 1024 * 1024
        {
            let _ = self.prefer(LISTS, &json);
        }
    }
    fn lists(&mut self) -> Result<Vec<Collection>> {
        if self.offline {
            return Ok(self.list_cache());
        }
        let lists = self.online(async |s| s.collections(None, false).await)?;
        self.cache_lists(&lists);
        Ok(lists)
    }
    pub(super) fn get_collection(&mut self, i: Uuid) -> Result<Collection> {
        let mut cache = self.list_cache();
        if self.offline {
            return cache.into_iter().find(|c| c.collection_id == i).ok_or(EDIT);
        }
        let mut loaded = self.online(async |s| s.collections(Some(i), false).await)?;
        cache.retain(|c| c.collection_id != i);
        if let Some(list) = loaded.pop() {
            cache.insert(0, list.clone());
            self.cache_lists(&cache);
            return Ok(list);
        }
        self.cache_lists(&cache);
        Err(EDIT)
    }
    fn collection_index(&mut self, choosing: bool) -> Result<Panel> {
        let mut p = Panel {
            title: if choosing {
                "加入书单"
            } else {
                "我的书单"
            }
            .into(),
            ..Default::default()
        };
        let lists = self.lists()?;
        if !self.offline {
            let mut create = Cmd::new(
                if choosing {
                    "新建并加入"
                } else {
                    "新建书单"
                },
                "list.create",
            )
            .prompt("填写书单名称，最多 100 个字符", "");
            if choosing {
                create.key = self.picker.as_ref().ok_or(STALE)?.ticket.to_string();
            }
            p.actions.push(create);
            p.actions.push(Cmd::new(
                "刷新",
                if choosing { "list.choose" } else { "lists" },
            ));
        }
        if choosing {
            let chosen = self.picker.as_ref().ok_or(STALE)?;
            let tracks = &self.edition.as_ref().ok_or(STALE)?.layout.tracks;
            p.note = if chosen.whole {
                "将添加整本专辑".into()
            } else {
                let labels = chosen
                    .chosen
                    .iter()
                    .filter_map(|i| tracks.get(*i))
                    .take(4)
                    .map(track_label)
                    .collect::<Vec<_>>();
                format!("已选 {} 集  ·  {}", chosen.chosen.len(), labels.join("、"))
            };
            if !chosen.whole {
                p.actions
                    .push(Cmd::new("返回选集", "list.page").key(chosen.ticket));
            }
        } else if self.offline {
            p.note = "仅显示本机缓存的书单，连播会跳过未下载或许可失效的条目。".into();
        } else if lists.is_empty() {
            p.note = "先新建书单，也可以在专辑「更多」里添加整本或单集。".into();
        }
        for c in lists {
            let group = format!("{}/{}", c.collection_id, c.revision);
            let mut actions = vec![];
            if choosing {
                let ticket = self.picker.as_ref().ok_or(STALE)?.ticket;
                actions
                    .push(Cmd::new("加入这份书单", "list.append").key(format!("{group}:{ticket}")));
            } else {
                actions.push(Cmd::new("查看书单", "list.view").key(c.collection_id));
                if !self.offline {
                    actions.push(
                        Cmd::new("重命名", "list.rename")
                            .key(&group)
                            .prompt("填写新的书单名称", title(&c)),
                    );
                    actions.push(
                        Cmd::new("删除", "list.delete")
                            .key(&group)
                            .confirm(&format!(
                                "删除书单《{}》？书目、收藏和已下载的音频都会保留。",
                                title(&c)
                            )),
                    );
                }
            }
            let count = c
                .items
                .iter()
                .filter(|e| e.source_track_id.is_some())
                .count();
            p.rows.push(Entry {
                title: title(&c).into(),
                info: format!("{} 本整书  ·  {} 集", c.items.len() - count, count),
                actions,
                ..Default::default()
            });
        }
        Ok(p)
    }

    fn picker(&mut self, action: &str, key: &str, value: &str, arg: i64) -> Result<Panel> {
        if action == "list.prepare" || action == "list.pick" {
            let (album, track) = key.split_once(':').unwrap_or((key, ""));
            self.verify_album(album)?;
            let mut chosen = BTreeSet::new();
            if !track.is_empty() {
                let track = id(track)?;
                let index = self
                    .edition
                    .as_ref()
                    .ok_or(STALE)?
                    .layout
                    .tracks
                    .iter()
                    .position(|t| t.track_id == track)
                    .ok_or(STALE)?;
                chosen.insert(index);
            }
            self.picker = Some(Picker {
                ticket: Uuid::new_v4(),
                album: album.into(),
                query: String::new(),
                chosen,
                whole: track.is_empty() && action == "list.prepare",
            });
            if action == "list.prepare" {
                return self.collection_index(true);
            }
        }
        let selection = self.picker.as_ref().ok_or(STALE)?;
        if action != "list.pick" && selection.ticket.to_string() != key {
            return Err(STALE);
        }
        self.verify_album(&selection.album)?;
        let tracks = &self.edition.as_ref().ok_or(STALE)?.layout.tracks;
        let pick = self.picker.as_mut().ok_or(STALE)?;
        let token = pick.ticket;
        let mut start = if action == "list.page" {
            arg.max(0) as usize
        } else {
            0
        };
        if action == "list.find" {
            if value.chars().count() > 128 {
                return Err("搜索词最多 128 个字符");
            }
            pick.query = value.trim().to_string()
        }
        let indexes: Vec<_> = tracks
            .iter()
            .enumerate()
            .filter(|(i, t)| album::matches(i + 1, t.label.as_deref().unwrap_or(""), &pick.query))
            .map(|(i, _)| i)
            .collect();
        if action == "list.toggle" {
            let i = arg as usize;
            let index = indexes.iter().position(|j| *j == i).ok_or(STALE)?;
            start = index / PAGE * PAGE;
            if !pick.chosen.remove(&i) {
                pick.chosen.insert(i);
            }
        } else if action == "list.match" {
            pick.chosen.extend(indexes.iter().copied());
        } else if action == "list.none" {
            pick.chosen.clear();
        }
        let mut p = Panel {
            title: "选择要加入书单的单集".into(),
            note: format!(
                "已选 {} 集  ·  当前匹配 {} 集",
                pick.chosen.len(),
                indexes.len()
            ),
            ..Default::default()
        };
        p.actions
            .push(Cmd::new("搜索与范围", "list.find").key(token).prompt(
                "输入标题、集数或范围，例如 1,5-12。留空显示全部。",
                &pick.query,
            ));
        p.actions
            .push(Cmd::new("选中匹配项", "list.match").key(token));
        p.actions.push(Cmd::new("清空选择", "list.none").key(token));
        if !pick.chosen.is_empty() {
            p.actions
                .push(Cmd::new("核对并加入", "list.choose").key(token));
        }
        nav(
            &mut p,
            "list.page",
            &token.to_string(),
            start,
            indexes.len(),
        );
        for &i in indexes.iter().skip(start).take(PAGE) {
            let t = &tracks[i];
            let selected = pick.chosen.contains(&i);
            p.rows.push(Entry {
                title: format!("{}   {}", i + 1, track_label(t)),
                info: clock(t.duration_ms),
                flags: selected.into(),
                actions: vec![
                    Cmd::new(if selected { "✓ 已选" } else { "选择" }, "list.toggle")
                        .key(token)
                        .arg(i as i64),
                ],
                ..Default::default()
            });
        }
        Ok(p)
    }

    fn add_members(&self, ticket: &str) -> Result<Vec<Member>> {
        let pick = self
            .picker
            .as_ref()
            .filter(|p| p.ticket.to_string() == ticket)
            .ok_or(STALE)?;
        let item_id = self.verify_album(&pick.album)?;
        if pick.whole {
            return Ok(vec![Member {
                item_id,
                track_id: None,
            }]);
        }
        let tracks = &self.edition.as_ref().ok_or(STALE)?.layout.tracks;
        if pick.chosen.is_empty() {
            return Err("请至少选择一集");
        }
        pick.chosen
            .iter()
            .map(|i| {
                Ok(Member {
                    item_id,
                    track_id: Some(tracks.get(*i).ok_or(STALE)?.track_id),
                })
            })
            .collect()
    }
    pub(super) fn collection_panel(
        &mut self,
        op: &str,
        key: &str,
        value: &str,
        arg: i64,
    ) -> Result<Panel> {
        if self.offline && !matches!(op, "lists" | "list.view") {
            return Err("离线时无法编辑书单");
        }
        if matches!(
            op,
            "list.pick"
                | "list.prepare"
                | "list.find"
                | "list.page"
                | "list.match"
                | "list.none"
                | "list.toggle"
        ) {
            return self.picker(op, key, value, arg);
        }
        match op {
            "lists" | "list.choose" => return self.collection_index(op == "list.choose"),
            "list.view" => return self.collection_view(id(key)?, arg.max(0) as usize),
            "list.download" => {
                let items = self.get_collection(id(key.split_once('/').ok_or(EDIT)?.0)?)?;
                let plan = download_plan(&items);
                if plan.is_empty() || key != download_key(&items, &plan) {
                    return Err(EDIT);
                }
                let added = self.downloads.as_ref().ok_or(SIGN_IN)?.schedule(&plan)?;
                let mut p = self.transfers("transfers", "", "", 0)?;
                p.note = format!(
                    "已加入 {added} 本，跳过已有任务 {} 本。下载前将逐本核对授权。",
                    plan.len() - added
                );
                p.actions.insert(
                    0,
                    Cmd::new("返回书单", "list.view").key(items.collection_id),
                );
                return Ok(p);
            }
            "list.create" => {
                let i = Uuid::new_v4();
                let members = if key.is_empty() {
                    vec![]
                } else {
                    self.add_members(key)?
                };
                self.online(async |s| s.edit_collection(i, 0, value, &[], &members).await)
                    .map_err(revision)?;
                self.picker = None;
                return self.collection_view(i, 0);
            }
            "list.delete" => {
                let (i, rev) = list_key(key)?;
                self.online(async |s| s.delete_collection(i, rev).await)
                    .map_err(revision)?;
                return self.collection_index(false);
            }
            _ => {}
        }
        let (base, ticket) = key.split_once(':').unwrap_or((key, ""));
        let (i, rev) = list_key(base)?;
        let c = self.get_collection(i)?;
        if c.revision != rev {
            return Err(EDIT);
        }
        let members: Vec<_> = c.items.iter().map(|entry| entry.member()).collect();
        let (before, after) = match op {
            "list.append" => {
                let mut add = self.add_members(ticket)?;
                add.retain(|v| !members.contains(v));
                if add.is_empty() {
                    return Err("所选内容已在这份书单中");
                }
                (vec![], add)
            }
            "list.rename" => (vec![], vec![]),
            "list.remove" => (vec![*members.get(arg as usize).ok_or(EDIT)?], vec![]),
            "list.up" | "list.down" => {
                let groups = groups(&members);
                let n = groups
                    .iter()
                    .position(|r| r.start == arg as usize)
                    .ok_or(EDIT)?;
                let start = if op == "list.up" {
                    n.checked_sub(1).ok_or(EDIT)?
                } else {
                    n
                };
                let end = groups.get(start + 1).ok_or(EDIT)?;
                let first = &groups[start];
                let mut new = members[first.start..end.end].to_vec();
                new.rotate_left(first.len());
                (members[first.start..end.end].to_vec(), new)
            }
            _ => return Err(INVALID_PAGE),
        };
        let name = if op == "list.rename" {
            value
        } else {
            title(&c)
        };
        self.online(async |s| s.edit_collection(i, rev, name, &before, &after).await)
            .map_err(revision)?;
        self.picker = None;
        self.collection_view(i, (arg.max(0) as usize / PAGE) * PAGE)
    }
    fn collection_view(&mut self, i: Uuid, offset: usize) -> Result<Panel> {
        let c = self.get_collection(i)?;
        let mut p = Panel {
            title: title(&c).into(),
            actions: vec![
                Cmd::new("所有书单", "lists"),
                Cmd::new("刷新", "list.view").key(i),
            ],
            ..Default::default()
        };
        let key = format!("{i}/{}", c.revision);
        let mut order = Order {
            targets: vec![],
            origin: Origin::List(i),
            paged: false,
        };
        let mut indexes = vec![];
        for entry in &c.items {
            let mut available = entry.track_current != Some(false)
                && entry.preview.as_ref().is_none_or(|v| v.playable)
                && (entry.source_track_id.is_none()
                    || (entry.track.is_some() && entry.media_version_id.is_some()));
            if self.offline {
                available = available
                    && self.downloads.as_ref().is_some_and(|d| {
                        d.catalog
                            .get(entry.item_id)
                            .is_ok_and(|v| v.0.state == downloads::READY)
                    });
            }
            indexes.push(available.then_some(order.targets.len()));
            if available {
                order.targets.push(Target {
                    item: entry.item_id,
                    title: entry.title.clone(),
                    version: entry.media_version_id,
                    track: entry.track.clone(),
                });
            }
        }
        p.note = if c.items.is_empty() {
            "书单为空。打开专辑，在「更多」中添加整本或单集。".into()
        } else {
            format!(
                "共 {} 项  ·  可播放 {} 项  ·  同专辑的单集按原顺序排列",
                c.items.len(),
                order.targets.len()
            )
        };
        let count = order.targets.len();
        let ticket = self.sequence.prepare(order);
        if count > 0 {
            p.actions
                .push(Cmd::new("全部连播", "order.start").key(ticket));
        }
        if self.downloads.as_ref().is_some_and(|m| m.enabled) {
            let plan = download_plan(&c);
            if !plan.is_empty() {
                p.actions.push(Cmd::new("下载书单","list.download").key(download_key(&c,&plan))
                    .confirm(&format!("将按顺序下载「{}」中最多 {} 本专辑。选集也会下载整本，已有任务会跳过。将使用当前网络，下载前逐本核对权限。确认加入队列吗？",title(&c),plan.len())));
            }
        }
        let start = offset.min((c.items.len().saturating_sub(1) / PAGE) * PAGE);
        nav(&mut p, "list.view", &i.to_string(), start, c.items.len());
        let members = c.items.iter().map(|e| e.member()).collect::<Vec<_>>();
        let ranges = groups(&members);
        for (index, entry) in c.items.iter().enumerate().skip(start).take(PAGE) {
            let mut actions = vec![];
            if let Some(at) = indexes[index] {
                actions.push(
                    Cmd::new("从这里连播", "order.start")
                        .key(ticket)
                        .arg(at as i64),
                );
            }
            if !self.offline {
                if let Some(g) = ranges.iter().find(|v| v.start == index) {
                    if index > 0 {
                        actions.push(Cmd::new("整组上移", "list.up").key(&key).arg(index as i64));
                    }
                    if g.end < c.items.len() {
                        actions.push(
                            Cmd::new("整组下移", "list.down")
                                .key(&key)
                                .arg(index as i64),
                        );
                    }
                }
                actions.push(
                    Cmd::new("移除", "list.remove")
                        .key(&key)
                        .arg(index as i64)
                        .confirm("从这份书单移除该项？"),
                );
            }
            let mut info = entry
                .track
                .as_ref()
                .map(track_label)
                .unwrap_or_else(|| "整本专辑".into());
            if indexes[index].is_none() {
                info.push_str("  ·  暂不可播放");
            }
            p.rows.push(Entry {
                title: format!("{}   {}", index + 1, entry.title),
                info,
                actions,
                ..Default::default()
            });
        }
        Ok(p)
    }
}
