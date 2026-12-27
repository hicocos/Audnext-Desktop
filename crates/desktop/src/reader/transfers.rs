use super::{
    library::id,
    panels::{Command as Cmd, Entry, Panel, RowMeter, TransferSummary},
    *,
};
use downloads::{DENIED, EXPIRED, FAILED, PAUSED, QUEUED, READY, RUNNING, tasks::PAGE};

const FILTERS: [&str; 4] = ["全部", "未完成", "许可提醒", "按占用排序"];
const STALE: &str = "下载任务已变化，请刷新后重试";
fn view(label: &str, filter: usize, page: usize) -> Cmd {
    Cmd::new(label, "transfers").arg((page * 4 + filter) as i64)
}

impl Reader {
    pub(super) fn transfers(&mut self, op: &str, key: &str, arg: i64) -> Result<Panel> {
        if !(0..=i64::from(u32::MAX)).contains(&arg) {
            return Err(INVALID_PAGE);
        }
        let manager = self.downloads.as_ref().ok_or(SIGN_IN)?;
        let mut message = String::new();
        match op {
            "transfers" | "transfers.monitor" => {}
            "transfers.network" if matches!(key, "any" | "unmetered") => {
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
                let (item, version) = key.split_once('/').ok_or(STALE)?;
                let item = id(item)?;
                let version = version.parse::<Uuid>().map_err(|_| STALE)?;
                let playing = self
                    .playing
                    .as_ref()
                    .is_some_and(|s| s.local && s.album.item_id == item);
                if playing {
                    return Err("本机副本正在收听，请先停止播放");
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
        let filter = arg as usize % 4;
        let list = manager.tasks(filter as i64, arg as usize / 4)?;
        let page = list.page;
        let current = (page * 4 + filter) as i64;
        let (overview, _) = manager.overview()?;
        if message.is_empty() {
            message = if filter == 2 {
                "列出授权失效和 3 天内到期的专辑。许可期限由站点决定。".into()
            } else {
                let mut s = format!("本机共 {} 本", overview.count);
                if let Some(free) = manager.space() {
                    s.push_str(&format!("  ·  可用空间 {free}"));
                }
                s
            }
        }
        let restricted = manager.network.restricted();
        let policy = if restricted {
            "仅非计费网络下载"
        } else {
            "不限网络下载"
        };
        message.push_str(&format!(
            "\n{}  ·  {policy}",
            downloads::network::description()
        ));
        let switch = if restricted {
            Cmd::new("允许计费网络", "transfers.network").key("any")
                .confirm("当前账号将允许使用热点、计费或低数据模式网络下载。等待网络的任务会自动继续，可能产生流量费用。")
        } else {
            Cmd::new("仅非计费下载", "transfers.network").key("unmetered")
        };
        let mut p = Panel {
            title: "下载管理".into(),
            transfers: Some(TransferSummary {
                ready: overview.done,
                pending: list.pending,
                paused: list.paused,
                failed: list.failed,
                size: downloads::size(overview.bytes),
            }),
            value: current,
            note: message,
            ..Default::default()
        };
        for (i, label) in FILTERS.iter().enumerate() {
            let mut choice = view(label, i, 0);
            choice.tone = if filter == i { "activeTab" } else { "tab" };
            p.actions.push(choice);
        }
        p.actions.extend([
            view("刷新", filter, page),
            switch.arg(current),
            Cmd::new("存储管理", "storage"),
        ]);
        if manager.enabled {
            p.actions.push(Cmd::new("批量更新许可", "batch.renew"));
        }
        p.actions.push(Cmd::new("整理下载空间", "batch.remove"));
        if list.pending > 0 {
            p.actions.push(
                Cmd::new(
                    &format!("全部暂停 ({})", list.pending),
                    "transfers.pause_all",
                )
                .arg(current),
            );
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
        if (page + 1) * PAGE < list.total {
            p.actions.push(view("下一页", filter, page + 1));
        }
        if list.total == 0 {
            p.rows.push(Entry {
                title: if filter == 2 {
                    "暂无需要处理的许可"
                } else if filter == 1 {
                    "没有未完成的下载"
                } else {
                    "暂无下载任务"
                }
                .into(),
                info: if self.offline {
                    "登录原账号后可管理下载和许可。"
                } else {
                    "打开有下载权限的专辑，选择「下载专辑」。"
                }
                .into(),
                ..Default::default()
            });
        }
        for (n, t) in list.rows.into_iter().enumerate() {
            let key = format!("{}/{}", t.id, t.version);
            let s = t.status;
            let mut row = Entry {
                title: format!("{}. {}", page * PAGE + n + 1, t.title),
                key: key.clone(),
                meter: Some(RowMeter {
                    state: s.state,
                    fraction: if s.state == READY {
                        10_000
                    } else if s.total > 0 {
                        (i128::from(s.bytes) * 10_000 / i128::from(s.total)).clamp(0, 10_000) as i32
                    } else {
                        -1
                    },
                }),
                info: t.info,
                ..Default::default()
            };
            let cmd = |label: &str, action: &str| Cmd::new(label, action).key(&key).arg(current);
            if self
                .playing
                .as_ref()
                .is_some_and(|v| v.local && v.album.item_id == t.id)
            {
                row.flags = 1;
                row.detail = "正在收听本机副本".into();
            } else if matches!(s.state, QUEUED | RUNNING) {
                row.actions.push(cmd("暂停", "transfers.pause"));
                if s.state == QUEUED {
                    row.actions.push(cmd("优先下载", "transfers.next"));
                }
            } else {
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
