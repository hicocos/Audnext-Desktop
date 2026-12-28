//! Modal history is a short list of repeatable reads, never serialized panels
//! or command payloads. Reopening a parent rechecks its current permissions.
use super::{panels::Panel, *};
use serde::Serialize;

#[derive(Clone, PartialEq)]
struct Route {
    op: String,
    key: String,
    value: String,
    arg: i64,
    album: Option<(Uuid, Uuid)>,
}
#[derive(Clone)]
struct Page {
    route: Route,
    title: String,
    offset: i64,
}

#[derive(Default)]
pub(super) struct Navigation {
    current: Option<Page>,
    trail: Vec<Page>,
}
#[derive(Serialize)]
struct View {
    #[serde(flatten)]
    panel: Panel,
    previous: String,
    offset: i64,
}

impl Route {
    fn read(op: &str, key: &str, value: &str, arg: i64) -> Option<Self> {
        // Only a search field on an explicitly known read can be replayed.
        // Never retain a password, code, feedback body, file path or note.
        let (op, key, value, arg) = match op {
            "tools" | "mini" | "home.edit" | "notebook" | "notebook.problems" | "appearance"
            | "playback" | "sound" | "output" | "storage" | "subtitles" | "about"
            | "about.help" | "account" | "account.devices" | "account.revoked"
            | "account.email" | "account.telegram" | "points" | "discover" | "library"
            | "album.tools" | "album.description" | "marks" | "order.current" => (op, "", "", 0),
            "lists" | "list.restore" | "marks.filter" | "notebook.restore" => {
                (op, key, value.trim(), arg)
            }
            "transfers" | "transfers.sort" => ("transfers", "", value.trim(), arg),
            "sync.center" | "search.history" | "listen" | "local.days" | "account.security" => {
                (op, "", "", arg)
            }
            "inbox" | "sync.conflicts" | "feedback" | "history" | "recent" | "tracks"
            | "tracks.album" | "tracks.albums" | "goal" | "chapter.tools" | "cue.tools"
            | "list.view" | "discover.related" | "discover.people" | "order.page"
            | "feedback.album" => (op, key, "", arg),
            "marks.search" | "marks.page" | "discover.search" | "discover.page" => {
                (op, key, value.trim(), arg)
            }
            _ => return None,
        };
        if key.len() > 2048 || value.len() > 512 {
            return None;
        }
        Some(Self {
            op: op.into(),
            key: key.into(),
            value: value.into(),
            arg,
            album: None,
        })
    }

    fn contextual(&self) -> bool {
        matches!(
            self.op.as_str(),
            "album.tools"
                | "history"
                | "album.description"
                | "marks"
                | "marks.page"
                | "marks.search"
                | "marks.filter"
                | "chapter.tools"
                | "cue.tools"
                | "feedback.album"
        )
    }

    fn group(&self) -> &str {
        match self.op.as_str() {
            "discover.people" | "discover.search" | "discover.page" => "people",
            "marks.search" | "marks.page" | "marks.filter" => "marks",
            "list.restore" => "list.view",
            "notebook.restore" | "notebook.problems" => "notebook",
            "listen" | "local.days" => "days",
            "order.page" => "order.current",
            op => op,
        }
    }
    fn same_view(&self, other: &Route) -> bool {
        self.group() == other.group()
            && self.album == other.album
            && match self.group() {
                "list.view" | "discover.related" | "tracks.album" => self.key == other.key,
                // Older pages only expose a forward cursor. Keep a way back.
                "inbox" | "sync.conflicts" | "feedback" | "history" | "recent" | "tracks"
                | "tracks.albums" => self == other,
                _ => true,
            }
    }
}

impl Navigation {
    fn show(&mut self, route: Option<Route>, title: &str, offset: i64, update: bool) -> i64 {
        if update
            && let Some(current) = &self.current
            && current.title == title
        {
            return offset;
        }
        if update && self.current.is_none() && self.trail.last().is_some_and(|p| p.title == title) {
            self.current = self.trail.pop();
            return self.current.as_ref().map_or(0, |p| p.offset);
        }
        let mut scroll = 0;
        if let Some(route) = &route
            && let Some(index) = self.trail.iter().rposition(|p| p.route == *route)
        {
            scroll = self.trail[index].offset;
            self.trail.truncate(index);
        } else if let Some(mut old) = self.current.take() {
            if route.as_ref().is_some_and(|r| r.same_view(&old.route)) {
                if route.as_ref() == Some(&old.route) {
                    scroll = offset;
                }
            } else {
                old.offset = offset;
                if self.trail.len() == 12 {
                    self.trail.remove(0);
                }
                self.trail.push(old);
            }
        }
        self.current = route.map(|route| Page {
            route,
            title: title.chars().take(72).collect(),
            offset: scroll,
        });
        scroll
    }
    fn previous(&self) -> String {
        self.trail
            .last()
            .map_or(String::new(), |page| page.title.clone())
    }
}

impl Reader {
    pub fn visit_panel(
        &mut self,
        op: &str,
        key: &str,
        value: &str,
        arg: i64,
        offset: i64,
    ) -> Result<String> {
        if offset < 0 || !self.active() {
            self.navigation = Navigation::default();
        }
        let offset = offset.clamp(0, 10_000_000);
        let (panel, restore) = if op == "panel.back" {
            let back = self
                .navigation
                .trail
                .last()
                .cloned()
                .ok_or("已经是第一页")?;
            let r = &back.route;
            if r.contextual() && r.album != self.album_context().ok() {
                return Err("当前专辑已变化，请重新打开面板");
            }
            let panel = self.panel_data(&r.op, &r.key, &r.value, r.arg)?;
            if !panel.navigate.is_empty() {
                return Err(INVALID_PAGE);
            }
            self.navigation.trail.pop();
            let at = back.offset;
            self.navigation.current = Some(back);
            (panel, at)
        } else {
            let panel = self.panel_data(op, key, value, arg)?;
            let mut restore = 0;
            if panel.navigate.is_empty() && self.active() {
                let value = panel
                    .transfers
                    .as_ref()
                    .map_or(value, |summary| summary.query.as_str());
                // Use only the resulting read and displayed search. Creation,
                // renaming, annotation text and selection commands are never
                // replayable, even when a write changed the panel title.
                let route = match panel.reading.as_ref() {
                    Some(v) if v.kind == "notebook" => {
                        self.notebook_location().and_then(|(book, state)| {
                            Route::read("notebook.restore", &book, &v.query, state)
                        })
                    }
                    Some(v) if v.kind == "lists" => Route::read("lists", "", &v.query, panel.value),
                    Some(v) if v.kind == "list" => panel
                        .actions
                        .iter()
                        .find(|c| c.action == "list.reload")
                        .and_then(|c| Route::read("list.restore", &c.key, &v.query, panel.value)),
                    Some(v) if v.kind == "marks" => panel
                        .actions
                        .iter()
                        .find(|c| c.action == "marks.search")
                        .and_then(|c| Route::read("marks.filter", &c.key, &v.query, panel.value)),
                    _ => Route::read(op, key, value, arg),
                };
                let route = route.map(|mut route| {
                    if op == "discover.related" {
                        route.arg = panel.value;
                    }
                    if route.contextual() {
                        route.album = self.album_context().ok();
                    }
                    route
                });
                let update = route.is_none()
                    && !matches!(
                        op,
                        "inbox.open"
                            | "inbox.announcement"
                            | "points.preview"
                            | "marks.review"
                            | "list.download"
                    );
                restore = self.navigation.show(route, &panel.title, offset, update);
                // Query/filter changes start at the first row. Switching
                // selection, editing or picking from a page preserves the row.
                if matches!(
                    op,
                    "notebook.search"
                        | "notebook.page"
                        | "notebook.group"
                        | "notebook.status"
                        | "notebook.pending"
                        | "notebook.reset"
                        | "notebook.book"
                        | "notebook.all"
                        | "notebook.books.pick"
                        | "notebook.books.page"
                        | "notebook.books.search"
                        | "list.find"
                        | "list.selected"
                        | "list.page"
                        | "list.catalog.search"
                        | "list.catalog.next"
                        | "list.catalog.previous"
                        | "list.catalog.review"
                        | "list.catalog.back"
                        | "list.first"
                        | "list.last"
                        | "list.search"
                        | "list.turn"
                        | "list.filter"
                        | "list.reset"
                ) {
                    restore = 0;
                }
                // The batch token changes with each edit and must not be
                // replayed. Keep only the current selection sheet's offset.
                if matches!(
                    op,
                    "batch.toggle"
                        | "batch.clear"
                        | "batch.pick"
                        | "list.toggle"
                        | "list.match"
                        | "list.catalog.toggle"
                        | "notebook.toggle"
                        | "notebook.pick"
                        | "notebook.clear"
                ) {
                    restore = offset;
                }
            }
            (panel, restore)
        };
        serde_json::to_string(&View {
            panel,
            previous: self.navigation.previous(),
            offset: restore,
        })
        .map_err(|_| "无法显示内容")
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn back_only_reloads_known_reads_and_restores_offset() {
        let mut h = Navigation::default();
        for op in [
            "account.password",
            "inbox.open",
            "inbox.delete",
            "avatar.upload",
            "points.confirm",
            "points.renew",
            "feedback.send",
            "marks.edit",
            "transfers.remove",
            "list.create",
            "export.save",
            "about.open",
            "playback.jump",
            "list.append",
            "list.move",
            "list.catalog.save",
            "notebook.delete",
            "notebook.edit",
            "notebook.marks.local",
        ] {
            assert!(Route::read(op, "key", "hidden", 1).is_none());
        }
        let read = |op| Route::read(op, "", "", 0);
        h.show(read("tools"), "我的收听", 0, false);
        h.show(read("playback"), "播放设置", 217, false);
        assert_eq!(h.show(None, "播放设置", 310, true), 310);
        assert_eq!(h.previous(), "我的收听");
        h.show(read("sound"), "音效", 320, false);
        assert_eq!(h.show(read("playback"), "播放设置", 0, false), 320);
        assert_eq!(h.trail.len(), 1);
        assert_eq!(h.show(read("tools"), "我的收听", 0, false), 217);
        assert!(h.trail.is_empty());
    }
}
