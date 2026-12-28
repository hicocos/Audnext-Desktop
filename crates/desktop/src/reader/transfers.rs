//! The transfer sheet is a view of the local queue. Search, sorting and
//! polling must never fetch book details or implicitly grant an extension.
use super::{
    library::{duration, id},
    panels::{Command as Cmd, Entry, Panel, RowMeter, TransferLine, TransferSummary},
    *,
};
use downloads::{
    DENIED, EXPIRED, FAILED, PAUSED, QUEUED, READY, RUNNING,
    tasks::{PAGE, Task},
};

const FILTERS: [&str; 5] = ["全部", "未完成", "许可提醒", "可收听", "失败"];
const ORDERS: [&str; 6] = [
    "任务顺序",
    "最近添加",
    "占用空间",
    "许可到期",
    "书名",
    "最近收听",
];
const ORDER: &str = "downloads.manager.order";
const STALE: &str = "下载任务已变化，请刷新后重试";

// Version the cursor so that old page * 4 + filter reads (including the
// one-off size sort) remain usable. The encoded value fits even on 32-bit.
const VIEW: i64 = 1 << 32;
fn cursor(filter: usize, page: usize) -> i64 {
    VIEW + (page * 8 + filter) as i64
}
fn decode(arg: i64) -> Result<(usize, usize)> {
    if (0..VIEW).contains(&arg) {
        let filter = arg as usize % 4;
        return Ok((if filter == 3 { 0 } else { filter }, arg as usize / 4));
    }
    let encoded = u32::try_from(arg.checked_sub(VIEW).ok_or(INVALID_PAGE)?)
        .map_err(|_| INVALID_PAGE)? as usize;
    if encoded % 8 >= FILTERS.len() {
        return Err(INVALID_PAGE);
    }
    Ok((encoded % 8, encoded / 8))
}
fn view(label: &str, filter: usize, page: usize) -> Cmd {
    Cmd::new(label, "transfers").arg(cursor(filter, page))
}
fn identity(key: &str) -> Result<(Uuid, Uuid)> {
    let (item, version) = key.split_once('/').ok_or(STALE)?;
    Ok((id(item)?, version.parse().map_err(|_| STALE)?))
}

pub(super) fn fraction(part: i64, total: i64) -> i32 {
    if total <= 0 || part < 0 {
        return -1;
    }
    (i128::from(part) * 10_000 / i128::from(total)).clamp(0, 10_000) as i32
}
pub(super) fn line(
    task: &Task,
    active: bool,
    waiting: Option<&str>,
    offline: bool,
) -> TransferLine {
    let s = task.status;
    let remaining = s.until.saturating_sub(downloads::now());
    let due = s.state == READY && remaining <= 3 * 86400;
    let listened = if s.state == READY {
        fraction(task.position, task.duration)
    } else {
        -1
    };
    let label = match s.state {
        READY if active => "当前收听",
        READY if due => "许可将到期",
        READY => "可离线收听",
        QUEUED | RUNNING if waiting.is_some() => "等待网络",
        QUEUED => "排队中",
        RUNNING => "正在下载",
        PAUSED => "已暂停",
        FAILED => "下载失败",
        DENIED => "授权失效",
        _ => "许可已过期",
    };
    let caption = match s.state {
        READY => {
            let mut parts = vec![];
            if listened == 10_000 {
                parts.push("已播至结尾".into());
            } else if task.position > 0 && listened >= 0 {
                parts.push(format!(
                    "已听 {}% · 还剩 {}",
                    listened / 100,
                    duration(task.duration - task.position)
                ));
            } else if task.duration > 0 {
                parts.push(duration(task.duration));
            }
            if due {
                let minutes = (remaining.max(1) - 1) / 60 + 1;
                parts.push(if minutes <= 60 {
                    format!("许可剩余 {minutes} 分钟")
                } else {
                    format!("许可剩余 {} 小时", (minutes + 59) / 60)
                });
            }
            if task.position_only {
                parts.push("进度仅存本机".into());
            }
            parts.join("  ·  ")
        }
        PAUSED | FAILED if offline => "登录原账号后可继续下载".into(),
        PAUSED if s.bytes > 0 => "已保留分片，继续时从断点下载".into(),
        DENIED if !offline => "恢复权限后可重新验证".into(),
        DENIED | EXPIRED if offline => "请联网登录原账号，复核下载权限".into(),
        EXPIRED => "更新许可无需重新下载音频".into(),
        _ => String::new(),
    };
    TransferLine {
        label: label.into(),
        caption,
        warning: due || s.state >= FAILED,
        listened,
    }
}

impl Reader {
    // The key is a pair, not a filename, and is bound to the active profile.
    // A panel that outlives a replacement cannot display the new edition.
    pub fn transfer_cover(&self, key: &str) -> Option<Vec<u8>> {
        let (item, version) = identity(key).ok()?;
        let catalog = &self.downloads.as_ref()?.catalog;
        if !self.active() || version.is_nil() {
            return None;
        }
        catalog.transfer_cover(item, version).ok()?
    }

    fn play_transfer(&mut self, key: &str) -> Result<Panel> {
        let (item, version) = identity(key)?;
        let catalog = &self.downloads.as_ref().ok_or(SIGN_IN)?.catalog;
        if version.is_nil()
            || catalog.version(item)? != version
            || catalog.get(item)?.0.state != READY
        {
            return Err(STALE);
        }
        let previous = (self.selected.take(), self.edition.take());
        let result = (|| {
            let (detail, _) = self.local_album(item)?;
            if !detail.unavailable.is_empty() {
                return Err(detail.unavailable);
            }
            let current = if self.current_selected() {
                self.status()?.state
            } else {
                0
            };
            match current {
                // “回到播放” is navigation. Keep a paused chapter paused.
                1..=3 => (),
                _ => {
                    let probe = self.player.as_ref().is_some_and(Player::probing);
                    let at = if detail.duration > 0
                        && self
                            .downloads
                            .as_ref()
                            .ok_or(SIGN_IN)?
                            .catalog
                            .at_end(item)?
                    {
                        0
                    } else {
                        -1
                    };
                    self.start(at, probe)?;
                }
            }
            Ok(Panel {
                navigate: "playing".into(),
                ..Default::default()
            })
        })();
        if result.is_err() && self.active() {
            (self.selected, self.edition) = previous;
        }
        result
    }

    pub(super) fn transfers(
        &mut self,
        op: &str,
        key: &str,
        query: &str,
        arg: i64,
    ) -> Result<Panel> {
        let (filter, requested) = decode(arg)?;
        // Shelf shortcuts prefill a local search. Titles can be longer than
        // an interactive query. They are data, never a command or file key.
        let title;
        let query = if op == "transfers" && key == "title" {
            title = query
                .trim()
                .chars()
                .take_while(|c| !c.is_control())
                .take(120)
                .collect::<String>();
            title.trim()
        } else {
            query.trim()
        };
        if query.chars().count() > 120 || query.chars().any(char::is_control) {
            return Err("请输入 120 字以内的单行关键词");
        }
        if op == "transfers.play" {
            return self.play_transfer(key);
        }
        let manager = self.downloads.as_ref().ok_or(SIGN_IN)?;
        let mut message = String::new();
        match op {
            "transfers" | "transfers.monitor" => {}
            "transfers.sort" => {
                let index = key
                    .parse::<usize>()
                    .ok()
                    .filter(|v| *v < ORDERS.len())
                    .ok_or(INVALID_PAGE)?;
                self.prefer(ORDER, &index.to_string())?;
            }
            "transfers.network" if manager.enabled && matches!(key, "any" | "unmetered") => {
                let restricted = key == "unmetered";
                self.prefer("downloads.unmetered", if restricted { "1" } else { "0" })?;
                manager.network.restrict(restricted);
                message = if restricted {
                    "仅在确认非计费网络后下载。已暂停的任务仍需手动继续。"
                } else {
                    "已允许在计费网络下载。手动暂停的任务保持暂停。"
                }
                .into();
            }
            "transfers.pause_all" | "transfers.resume_all" | "transfers.retry_all" => {
                let count = manager.batch(op)?;
                message = format!("已更新 {count} 项任务。");
            }
            _ => {
                let (item, version) = identity(key)?;
                let playing = self
                    .playing
                    .as_ref()
                    .is_some_and(|s| s.album.item_id == item);
                if playing && !matches!(op, "transfers.pause" | "transfers.next") {
                    return Err("正在收听这本书，请先停止播放");
                }
                let result = manager.edit(op, item, version);
                self.discard_expired();
                if !self.active() {
                    return Err(SIGN_IN);
                }
                result?;
                if op == "transfers.remove"
                    && self
                        .selected
                        .as_ref()
                        .is_some_and(|v| v.local && v.album.item_id == item)
                {
                    self.selected = None;
                    self.edition = None;
                }
                message = match op {
                    "transfers.renew" => "已向站点复核并更新离线许可。",
                    "transfers.next" => "将在当前任务结束后优先下载。",
                    "transfers.pause" => "已暂停，下载分片会保留。",
                    "transfers.remove" => "已移除本机副本，收听记录保留。",
                    _ => "已加入下载队列。",
                }
                .into();
            }
        }
        let manager = self.downloads.as_ref().ok_or(SIGN_IN)?;
        let order = if arg < VIEW && arg % 4 == 3 {
            2
        } else {
            self.preference(ORDER)?
                .parse::<usize>()
                .ok()
                .filter(|v| *v < ORDERS.len())
                .unwrap_or(0)
        };
        let list = manager.tasks(filter, order, requested, query)?;
        let page = list.page;
        let pages = list.total.div_ceil(PAGE);
        let current = cursor(filter, page);
        let restricted = manager.network.restricted();
        let policy = if restricted {
            "仅非计费网络下载"
        } else {
            "不限网络下载"
        };
        if message.is_empty() {
            message = if filter == 2 {
                "授权失效、已过期或 3 天内到期的许可".into()
            } else if self.offline {
                "离线模式  ·  仅使用本机文件，登录原账号后可更新许可".into()
            } else if let Some(wait) = manager.network.reason().filter(|_| list.pending > 0) {
                format!("{wait}  ·  {policy}")
            } else {
                format!("{}  ·  {policy}", downloads::network::description())
            };
        }
        let mut p = Panel {
            title: "下载管理".into(),
            transfers: Some(TransferSummary {
                ready: list.ready,
                // Never poll the service for these changes. Wake for a new
                // chunk, a playing position or a local licence deadline.
                refresh: if list.pending > 0 {
                    1
                } else if let Some(ttl) = list.expires_in {
                    let live = self
                        .playing
                        .as_ref()
                        .is_some_and(|v| v.local || self.substituted());
                    ttl.clamp(1, if live { 3 } else { 60 }) as u32
                } else {
                    0
                },
                pending: list.pending,
                paused: list.paused,
                failed: list.failed,
                size: downloads::size(list.bytes),
                duration: duration(list.duration),
                free: manager.space().unwrap_or_default(),
                count: list.count,
                due: list.due,
                offline: self.offline,
                query: query.into(),
                location: if pages > 1 {
                    format!("共 {} 本  ·  第 {} / {pages} 页", list.total, page + 1)
                } else {
                    format!("共 {} 本", list.total)
                },
            }),
            value: current,
            note: message,
            ..Default::default()
        };
        for i in [0, 3, 1, 4, 2] {
            let mut choice = view(FILTERS[i], i, 0);
            choice.tone = if filter == i { "activeTab" } else { "tab" };
            choice.badge = Some(
                [
                    list.count,
                    list.pending + list.paused + list.failed,
                    list.due,
                    list.ready,
                    list.failed,
                ][i],
            );
            p.actions.push(choice);
        }
        for (i, label) in ORDERS.iter().enumerate() {
            let mut choice = Cmd::new(label, "transfers.sort")
                .key(i)
                .arg(cursor(filter, 0));
            choice.tone = if order == i { "activeSort" } else { "sort" };
            p.actions.push(choice);
        }
        p.actions
            .push(view("搜索下载", filter, 0).prompt("搜索本机书名、作者、演播或系列", query));
        p.actions.push(view("刷新", filter, page));
        if manager.enabled {
            let switch = if restricted {
                Cmd::new("允许计费网络", "transfers.network").key("any")
                    .confirm("当前账号将允许使用热点、计费或低数据模式网络下载。等待网络的任务会自动继续，可能产生流量费用。")
            } else {
                Cmd::new("仅非计费下载", "transfers.network").key("unmetered")
            };
            p.actions.push(switch.arg(current));
        }
        p.actions.push(Cmd::new("存储管理", "storage"));
        if manager.enabled && (list.ready > 0 || list.due > 0) {
            p.actions.push(Cmd::new("批量更新许可", "batch.renew"));
        }
        if list.count > list.pending {
            p.actions.push(Cmd::new("整理下载空间", "batch.remove"));
        }
        if list.pending > 0 {
            let mut pause = Cmd::new(
                &format!("全部暂停 ({})", list.pending),
                "transfers.pause_all",
            )
            .arg(current);
            if !query.is_empty() || filter != 0 {
                pause = pause
                    .confirm("暂停当前账号的全部下载？也包括筛选结果以外正在下载或排队的任务。");
            }
            p.actions.push(pause);
        }
        if manager.enabled && list.paused > 0 {
            p.actions.push(
                Cmd::new(
                    &format!("全部继续 ({})", list.paused),
                    "transfers.resume_all",
                )
                .arg(current)
                .confirm(&format!(
                    "继续当前账号全部 {} 项已暂停的下载？符合网络设置后会自动开始。",
                    list.paused
                )),
            );
        }
        if manager.enabled && list.failed > 0 {
            p.actions.push(
                Cmd::new(
                    &format!("重试失败项 ({})", list.failed),
                    "transfers.retry_all",
                )
                .arg(current)
                .confirm(&format!(
                    "将当前账号全部 {} 项失败任务再次排队？已下载的完整文件会先校验。",
                    list.failed
                )),
            );
        }
        if page > 0 {
            p.actions.push(view("上一页", filter, page - 1));
        }
        if page + 1 < pages {
            p.actions.push(view("下一页", filter, page + 1));
        }
        for action in &mut p.actions {
            if action.action.starts_with("transfers") {
                action.value = query.into();
            }
        }
        if !query.is_empty() {
            let mut clear = view("清除搜索", filter, 0);
            clear.tone = "clear";
            p.actions.push(clear);
        }
        if list.total == 0 {
            let title = if !query.is_empty() {
                "没有匹配的下载"
            } else {
                [
                    "暂无下载任务",
                    "没有未完成的下载",
                    "暂无需要处理的许可",
                    "暂无可离线收听的专辑",
                    "没有下载失败的任务",
                ][filter]
            };
            let info = if !query.is_empty() {
                "换个关键词，或清除搜索查看当前分类。"
            } else if filter != 0 && list.count > 0 {
                "选择「全部」查看其他下载。"
            } else if self.offline {
                "登录原账号后可添加下载和更新许可。"
            } else {
                "打开有下载权限的专辑，选择「下载专辑」。"
            };
            p.rows.push(Entry {
                title: title.into(),
                info: info.into(),
                ..Default::default()
            });
        }
        for mut t in list.rows {
            let key = format!("{}/{}", t.id, t.version);
            let s = t.status;
            let playing = self.playing.as_ref().filter(|v| v.album.item_id == t.id);
            let active = playing.is_some_and(|v| v.local || self.substituted());
            if active
                && let Some(status) = self.player.as_ref().and_then(|v| v.status().ok())
                && matches!(status.state, 1..=3)
                && (0..=t.duration).contains(&status.position)
            {
                t.position = status.position;
            }
            let presentation = line(&t, active, manager.network.reason(), self.offline);
            let mut row = Entry {
                title: t.title.clone(),
                key: key.clone(),
                flags: active.into(),
                meter: Some(RowMeter {
                    state: s.state,
                    fraction: if s.state == READY {
                        10_000
                    } else {
                        fraction(s.bytes, s.total)
                    },
                }),
                info: t.info,
                transfer: Some(presentation),
                ..Default::default()
            };
            let cmd = |label: &str, action: &str| {
                let mut c = Cmd::new(label, action).key(&key).arg(current);
                c.value = query.into();
                c
            };
            if s.state == READY {
                let label = if active {
                    "回到播放"
                } else if t.position > 0 && t.position < t.duration {
                    "继续听"
                } else if t.duration > 0 && t.position == t.duration {
                    "重新听"
                } else {
                    "本机播放"
                };
                row.actions.push(cmd(label, "transfers.play"));
            }
            if matches!(s.state, QUEUED | RUNNING) {
                row.actions.push(cmd("暂停", "transfers.pause"));
                if s.state == QUEUED {
                    row.actions.push(cmd("优先下载", "transfers.next"));
                }
            } else if playing.is_none() {
                if manager.enabled {
                    let action = match s.state {
                        READY | EXPIRED => cmd("更新许可", "transfers.renew"),
                        PAUSED => cmd("继续下载", "transfers.resume"),
                        FAILED => cmd("重试下载", "transfers.resume"),
                        DENIED => cmd("重新验证并下载", "transfers.resume"),
                        _ => return Err(STALE),
                    };
                    row.actions.push(action);
                }
                row.actions
                    .push(cmd("移除", "transfers.remove").confirm(&format!(
                        "移除「{}」的本机音频和临时分片，释放约 {}？站点收藏和收听记录会保留。",
                        t.title,
                        downloads::size(s.bytes)
                    )));
            }
            p.rows.push(row);
        }
        Ok(p)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn transfer_filters_keep_their_page_and_reject_invalid_cursors() {
        for page in [0, 1, 25000] {
            for filter in 0..FILTERS.len() {
                assert_eq!(decode(cursor(filter, page)), Ok((filter, page)));
            }
        }
        assert_eq!(decode(3), Ok((0, 0)));
        assert_eq!(decode(5), Ok((1, 1)));
        for invalid in [-1, VIEW + 7, i64::MAX, i64::MIN] {
            assert!(decode(invalid).is_err());
        }
        assert_eq!(fraction(0, 0), -1);
        assert_eq!(fraction(-1, 99), -1);
        assert_eq!(fraction(i64::MAX, i64::MAX), 10_000);
    }
}
