//! Named lists use optimistic revisions. Existing entries are edited by
//! source_track_id, but playback resolves the current timeline independently.
mod board;
mod catalog;
use super::{
    library::{STALE, clock, id, revision, track_label},
    panels::{Command as Cmd, Entry, Panel, Paper, Reading, location},
    sequence::{Order, Origin, Target},
    *,
};
use audnext_site::collections::{Collection, GroupMove, Member};
pub(super) use board::ListView;
use board::{Filter, existing_members, keyword};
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
    start: usize,
    selected_only: bool,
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
        // Do not leave a stale copy (including newly hidden books) behind
        // when a refreshed snapshot exceeds the local cache budget.
        let json = serde_json::to_string(lists)
            .ok()
            .filter(|v| v.len() <= 8 * 1024 * 1024)
            .unwrap_or_default();
        let _ = self.prefer(LISTS, &json);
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
                start: 0,
                selected_only: false,
                whole: track.is_empty() && action == "list.prepare",
            });
            if action == "list.prepare" {
                return self.list_index(true, Filter::default());
            }
        }
        let selection = self.picker.as_ref().ok_or(STALE)?;
        if action != "list.pick" && selection.ticket.to_string() != key {
            return Err(STALE);
        }
        self.verify_album(&selection.album)?;
        let tracks = &self.edition.as_ref().ok_or(STALE)?.layout.tracks;
        let pick = self.picker.as_mut().ok_or(STALE)?;
        if action == "list.find" {
            pick.query = keyword(value)?;
            pick.selected_only = false;
        }
        if action == "list.selected" {
            pick.selected_only = arg == 1;
        }
        let matching: Vec<_> = tracks
            .iter()
            .enumerate()
            .filter(|(i, t)| album::matches(i + 1, t.label.as_deref().unwrap_or(""), &pick.query))
            .map(|(i, _)| i)
            .collect();
        let mut start = match action {
            "list.page" => usize::try_from(arg).map_err(|_| STALE)?,
            "list.match" => pick.start,
            _ => 0,
        };
        if action == "list.toggle" {
            let i = usize::try_from(arg).map_err(|_| STALE)?;
            let pos = if pick.selected_only {
                pick.chosen.iter().position(|&n| n == i)
            } else {
                matching.iter().position(|&n| n == i)
            }
            .ok_or(STALE)?;
            start = pos / PAGE * PAGE;
            if !pick.chosen.remove(&i) {
                pick.chosen.insert(i);
            }
        } else if action == "list.match" && !pick.selected_only {
            pick.chosen.extend(matching.iter().copied());
        } else if action == "list.none" {
            pick.chosen.clear();
        }
        if pick.chosen.is_empty() {
            pick.selected_only = false;
        }
        let indexes: Vec<_> = if pick.selected_only {
            pick.chosen.iter().copied().collect()
        } else {
            matching.clone()
        };
        let pages = indexes.len().div_ceil(PAGE).max(1);
        start = (start / PAGE).min(pages - 1) * PAGE;
        pick.start = start;
        pick.ticket = Uuid::new_v4();
        let token = pick.ticket;
        let chosen = pick.chosen.len();
        let duration = pick
            .chosen
            .iter()
            .filter_map(|i| tracks.get(*i))
            .fold(0i64, |sum, t| sum.saturating_add(t.duration_ms));
        let mut p = Panel {
            title: "选集加入书单".into(),
            note: "可按标题、集数或范围搜索，例如 1,5-12。更换关键词时保留已选单集。".into(),
            reading: Some(Reading {
                kind: "pick",
                headline: format!("已选 {chosen} 集  ·  {}", clock(duration)),
                caption: self.selected.as_ref().ok_or(STALE)?.album.title.clone(),
                query: pick.query.clone(),
                placeholder: "搜索标题、集数或范围",
                location: location(start / PAGE, pages, indexes.len()),
                empty: "没有匹配的单集",
                guidance: "检查集数范围，或按 Esc 清除搜索。",
            }),
            ..Default::default()
        };
        if !pick.selected_only {
            p.actions.push(
                Cmd::new("搜索与范围", "list.find")
                    .key(token)
                    .prompt("输入标题、集数或范围", &pick.query)
                    .search(&pick.query),
            );
            if !matching.is_empty() {
                p.actions.push(
                    Cmd::new("全选匹配", "list.match")
                        .key(token)
                        .style("side", "list"),
                );
            }
        }
        let scope = if pick.query.is_empty() {
            "全部"
        } else {
            "匹配"
        };
        p.actions.push(
            Cmd::new(scope, "list.selected")
                .key(token)
                .filter(!pick.selected_only, matching.len()),
        );
        p.actions.push(
            Cmd::new("已选", "list.selected")
                .key(token)
                .arg(1)
                .filter(pick.selected_only, chosen),
        );
        if chosen > 0 {
            p.actions.push(
                Cmd::new("清空选择", "list.none")
                    .key(token)
                    .style("utility", ""),
            );
            p.actions.push(
                Cmd::new("选择书单", "list.choose")
                    .key(token)
                    .style("main", "playlist"),
            );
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
                title: track_label(t),
                paper: Some(Paper {
                    number: format!("{:02}", i + 1),
                    ..Default::default()
                }),
                info: clock(t.duration_ms),
                flags: selected.into(),
                actions: vec![
                    Cmd::new(if selected { "✓ 已选" } else { "选择" }, "list.toggle")
                        .key(token)
                        .arg(i as i64)
                        .style(if selected { "primary" } else { "side" }, ""),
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
        if self.offline
            && !matches!(
                op,
                "lists"
                    | "list.view"
                    | "list.restore"
                    | "list.play"
                    | "list.filter"
                    | "list.turn"
                    | "list.reset"
                    | "list.search"
                    | "list.pin"
                    | "list.sort"
                    | "list.open"
                    | "list.reload"
            )
        {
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
                | "list.selected"
                | "list.toggle"
        ) {
            return self.picker(op, key, value, arg);
        }
        match op {
            "list.choose"
                if self
                    .picker
                    .as_ref()
                    .is_none_or(|v| v.ticket.to_string() != key) =>
            {
                return Err(STALE);
            }
            "lists" | "list.choose" => {
                return self.list_index(op == "list.choose", Filter::from_route(value, arg)?);
            }
            "list.view" => {
                return self.collection_view(
                    id(key)?,
                    Filter {
                        page: arg.max(0) as usize / PAGE,
                        ..Default::default()
                    },
                );
            }
            "list.restore" => {
                return self.collection_view(id(key)?, Filter::from_route(value, arg)?);
            }
            "list.reload" => return self.collection_view(id(key)?, self.list_view.filter.clone()),
            "list.filter" | "list.turn" | "list.reset" | "list.search" | "list.pin"
            | "list.sort" => return self.list_browse(op, key, value, arg),
            "list.play" => return self.quick_list(key),
            "list.open" => return self.open_list_item(key, arg),
            "list.catalog" => return self.begin_catalog(key),
            op if op.starts_with("list.catalog.") => return self.edit_catalog(op, key, value, arg),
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
                return self.collection_view(i, Filter::default());
            }
            "list.delete" => {
                let (i, rev) = list_key(key)?;
                self.online(async |s| s.delete_collection(i, rev).await)
                    .map_err(revision)?;
                if let Ok(mut pins) = self.pinned_lists()
                    && pins.remove(&i)
                    && let Ok(data) = serde_json::to_string(&pins)
                {
                    let _ = self.prefer(board::PINS, &data);
                }
                let mut cache = self.list_cache();
                cache.retain(|c| c.collection_id != i);
                self.cache_lists(&cache);
                let filter = if self.list_view.index.is_some() {
                    self.list_view.filter.clone()
                } else {
                    Filter::default()
                };
                return self.list_index(false, filter);
            }
            _ => {}
        }
        let (base, ticket) = key.split_once(':').unwrap_or((key, ""));
        let (i, rev) = list_key(base)?;
        let c = self.get_collection(i)?;
        if c.revision != rev {
            return Err(EDIT);
        }
        // A grant or visibility change can remove members without changing
        // the list revision. Never apply a displayed ordinal to a different
        // sequence. Use source IDs here even after a compatible track remap.
        if matches!(
            op,
            "list.remove" | "list.up" | "list.down" | "list.first" | "list.last" | "list.move"
        ) {
            let shown = self.list_view.current.as_ref().ok_or(EDIT)?;
            if shown.collection_id != i
                || shown.revision != rev
                || !shown
                    .items
                    .iter()
                    .map(|e| e.member())
                    .eq(c.items.iter().map(|e| e.member()))
            {
                return Err(EDIT);
            }
        }
        let members: Vec<_> = c.items.iter().map(|entry| entry.member()).collect();
        let target = if op == "list.move" {
            let target = value
                .trim()
                .parse::<usize>()
                .ok()
                .and_then(|n| n.checked_sub(1))
                .filter(|n| *n < members.len())
                .ok_or("请填写书单内的有效序号")?;
            Some(target)
        } else {
            None
        };
        let edit = match op {
            "list.append" => {
                let mut add = self.add_members(ticket)?;
                let existing = existing_members(&c);
                add.retain(|v| !existing.contains(v));
                if add.is_empty() {
                    return Err("所选内容已在这份书单中");
                }
                ListEdit::Replace(vec![], add)
            }
            "list.rename" => ListEdit::Replace(vec![], vec![]),
            "list.remove" => {
                ListEdit::Replace(vec![*members.get(arg as usize).ok_or(EDIT)?], vec![])
            }
            "list.up" | "list.down" | "list.first" | "list.last" | "list.move" => move_group(
                &members,
                op,
                usize::try_from(arg).map_err(|_| EDIT)?,
                target,
                self.online(async |s| Ok(s.rules().collection_group_moves))?,
            )?,
            _ => return Err(INVALID_PAGE),
        };
        let name = if op == "list.rename" {
            value
        } else {
            title(&c)
        };
        self.online(async |s| match &edit {
            ListEdit::Replace(before, after) => {
                s.edit_collection(i, rev, name, before, after).await
            }
            ListEdit::Move(movement) => s.move_collection_group(i, rev, name, *movement).await,
        })
        .map_err(revision)?;
        self.picker = None;
        if op == "list.rename" && self.list_view.index.is_some() {
            let mut p = self.list_index(false, self.list_view.filter.clone())?;
            p.note = format!("已重命名为「{}」", value.trim());
            return Ok(p);
        }
        let mut filter = if op == "list.append" {
            Filter::default()
        } else {
            self.list_view.filter.clone()
        };
        if op == "list.first" {
            filter.page = 0;
        }
        if op == "list.last" {
            filter.page = usize::MAX;
        }
        if let Some(n) = target {
            filter.page = n / PAGE;
        }
        let mut panel = self.collection_view(i, filter)?;
        if op == "list.move" {
            panel.note = "书单顺序已更新，同一专辑的选集仍按集序排列。".into();
        }
        Ok(panel)
    }
}

enum ListEdit {
    Replace(Vec<Member>, Vec<Member>),
    Move(GroupMove),
}

fn move_group(
    members: &[Member],
    op: &str,
    index: usize,
    destination: Option<usize>,
    anchored: bool,
) -> Result<ListEdit> {
    let groups = groups(members);
    let position = groups.iter().position(|r| r.start == index).ok_or(EDIT)?;
    let target = match op {
        "list.move" => {
            let destination = destination.ok_or(EDIT)?;
            let target = groups
                .iter()
                .position(|r| r.contains(&destination))
                .ok_or(EDIT)?;
            if position == target {
                return Err("目标已在同一组，无需移动");
            }
            target
        }
        "list.first" => 0,
        "list.last" => groups.len() - 1,
        "list.up" => position.checked_sub(1).ok_or(EDIT)?,
        "list.down" => position + 1,
        _ => return Err(EDIT),
    };
    if target >= groups.len() || target == position {
        return Err(EDIT);
    }
    let from = members[groups[position].start];
    let anchor = members[groups[target].start];
    if position.abs_diff(target) == 1 {
        let base = if target < position {
            vec![anchor, from]
        } else {
            vec![from, anchor]
        };
        return Ok(ListEdit::Replace(base.clone(), vec![base[1], base[0]]));
    }
    if anchored {
        return Ok(ListEdit::Move(GroupMove {
            entry: from,
            anchor,
            after: target > position,
        }));
    }
    let lo = groups[target.min(position)].start;
    let hi = groups[target.max(position)].end;
    let old = members[lo..hi].to_vec();
    let mut new = old.clone();
    if target < position {
        new.rotate_right(groups[position].len())
    } else {
        new.rotate_left(groups[position].len())
    }
    Ok(ListEdit::Replace(old, new))
}

#[cfg(test)]
mod move_tests {
    use super::*;
    fn member(item: u128, track: Option<u128>) -> Member {
        Member {
            item_id: Uuid::from_u128(item),
            track_id: track.map(Uuid::from_u128),
        }
    }
    #[test]
    fn compact_album_edits_preserve_whole_books_and_original_track_ids() {
        let mut items = vec![member(1, None)];
        items.extend((1..=8234).map(|n| member(1, Some(n))));
        items.push(member(3, None));
        let ListEdit::Replace(before, after) =
            move_group(&items, "list.down", 0, None, false).unwrap()
        else {
            panic!()
        };
        assert_eq!(before.len(), 2);
        assert!(after[0] == items[1] && after[1] == items[0]);
        let ListEdit::Move(m) = move_group(&items, "list.last", 0, None, true).unwrap() else {
            panic!()
        };
        assert!(m.after && m.entry == items[0] && m.anchor == items[8235]);
        let ListEdit::Move(m) = move_group(&items, "list.first", 8235, None, true).unwrap() else {
            panic!()
        };
        assert!(!m.after && m.anchor == items[0]);
        let ListEdit::Replace(_, legacy) =
            move_group(&items, "list.first", 8235, None, false).unwrap()
        else {
            panic!()
        };
        assert!(legacy[0] == items[8235] && legacy[1] == items[0]);
    }
}
