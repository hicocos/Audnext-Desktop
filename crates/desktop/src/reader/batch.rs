//! Multi-select and review precede all removals. Native clients request just
//! one row per step, allowing cancellation and media commands between items.
use super::{
    panels::{Command as Cmd, Entry, Panel, RowMeter},
    *,
};
use downloads::{
    size,
    tasks::{Candidate, PAGE},
};
use std::{collections::BTreeSet, time::Instant};
const STALE: &str = "这份下载清单已变化或过期，请重新选择";

#[derive(PartialEq, Eq)]
enum Stage {
    Select,
    Review,
    Running,
}
pub(super) struct Batch {
    renew: bool,
    rows: Vec<Candidate>,
    selected: BTreeSet<usize>,
    page: usize,
    selection_page: usize,
    stage: Stage,
    token: Uuid,
    updated: Instant,
    total: usize,
    done: usize,
    success: usize,
    bytes: i64,
    errors: Vec<Entry>,
}

impl Batch {
    fn new(renew: bool, rows: Vec<Candidate>) -> Self {
        let selected = rows
            .iter()
            .enumerate()
            .filter_map(|(i, c)| c.due.then_some(i))
            .collect();
        Self {
            renew,
            rows,
            selected,
            page: 0,
            selection_page: 0,
            stage: Stage::Select,
            token: Uuid::new_v4(),
            updated: Instant::now(),
            total: 0,
            done: 0,
            success: 0,
            bytes: 0,
            errors: vec![],
        }
    }
    fn title(&self) -> &'static str {
        if self.renew {
            "批量更新许可"
        } else {
            "整理下载空间"
        }
    }
    fn amount(&self) -> String {
        let count = self.selected.len();
        if self.renew {
            format!("已选 {count} 本")
        } else {
            let bytes = self.selected.iter().fold(0i64, |sum, &i| {
                sum.saturating_add(self.rows[i].task.status.bytes)
            });
            format!("已选 {count} 本，约 {}", size(bytes))
        }
    }
    fn page_count(&self) -> usize {
        (if self.stage == Stage::Review {
            self.selected.len()
        } else {
            self.rows.len()
        })
        .div_ceil(PAGE)
        .max(1)
    }
    fn page_range(&self) -> std::ops::Range<usize> {
        let start = self.page * PAGE;
        start..(start + PAGE).min(self.rows.len())
    }
    fn cleanup_group(task: &downloads::tasks::Task, op: &str) -> bool {
        match op {
            "batch.finished" => {
                matches!(task.status.state, downloads::READY | downloads::EXPIRED)
                    && task.duration > 0
                    && task.position == task.duration
            }
            "batch.invalid" => matches!(task.status.state, downloads::DENIED | downloads::EXPIRED),
            "batch.failed" => task.status.state == downloads::FAILED,
            _ => false,
        }
    }
    fn change(&mut self, op: &str, arg: i64) -> Result<()> {
        let i = usize::try_from(arg).map_err(|_| STALE)?;
        match (&self.stage, op) {
            (Stage::Select, "batch.toggle") if self.page_range().contains(&i) => {
                if !self.selected.remove(&i) {
                    self.selected.insert(i);
                }
            }
            (Stage::Select, "batch.pick") => self.selected.extend(self.page_range()),
            (Stage::Select, "batch.clear") => self.selected.clear(),
            (Stage::Select, "batch.finished" | "batch.invalid" | "batch.failed") if !self.renew => {
                self.selected = self
                    .rows
                    .iter()
                    .enumerate()
                    .filter_map(|(n, c)| Self::cleanup_group(&c.task, op).then_some(n))
                    .collect();
                self.page = self.selected.first().copied().unwrap_or(0) / PAGE;
            }
            (Stage::Select, "batch.due") if self.renew => {
                self.selected = self
                    .rows
                    .iter()
                    .enumerate()
                    .filter_map(|(i, r)| r.due.then_some(i))
                    .collect();
            }
            (Stage::Select, "batch.review") if !self.selected.is_empty() => {
                self.stage = Stage::Review;
                self.selection_page = self.page;
                self.page = 0;
            }
            (Stage::Review, "batch.back") => {
                self.stage = Stage::Select;
                self.page = self.selection_page;
            }
            (Stage::Review, "batch.start") if !self.selected.is_empty() => {
                self.stage = Stage::Running;
                self.total = self.selected.len();
            }
            (Stage::Select | Stage::Review, "batch.page")
                if i < self.page_count() && self.page.abs_diff(i) == 1 =>
            {
                self.page = i
            }
            _ => return Err(STALE),
        }
        Ok(())
    }
    fn panel(&self, offline: bool) -> Panel {
        let review = self.stage == Stage::Review;
        let pages = self.page_count();
        let mut p = Panel {
            flags: 75,
            title: if review {
                format!("确认{}", self.title())
            } else {
                self.title().into()
            },
            note: format!(
                "{}  ·  第 {} / {pages} 页\n{}",
                self.amount(),
                self.page + 1,
                if review && !self.renew {
                    "仅删除本机音频与分片。站点收藏、收听记录及待同步数据会保留。"
                } else if review {
                    "仅更新已有文件的许可，不会重新下载音频。站点将重新核对权限和版本。"
                } else if self.renew {
                    "默认选中已过期和 3 天内到期的许可。正在收听的书已排除。"
                } else {
                    "按占用从大到小排列，已排除正在收听和排队下载的书。"
                }
            ),
            ..Default::default()
        };
        let cmd = |label: &str, op: &str| {
            let mut c = Cmd::new(label, op).key(self.token);
            c.tone = match op {
                "batch.start" if !self.renew => "remove",
                "batch.start" | "batch.review" => "primary",
                _ => c.tone,
            };
            c
        };
        let visible: Vec<_> = if review {
            p.actions.push(cmd("修改选择", "batch.back"));
            let warning = if self.renew {
                format!("向站点更新这 {} 本书的离线许可？", self.selected.len())
            } else {
                format!(
                    "{}。移除清单中的本机下载？此操作无法撤销，需要重新下载才能离线收听。",
                    self.amount()
                )
            };
            p.actions.push(
                cmd(
                    if self.renew {
                        "开始更新"
                    } else {
                        "移除所选下载"
                    },
                    "batch.start",
                )
                .confirm(&warning),
            );
            self.selected
                .iter()
                .skip(self.page * PAGE)
                .take(PAGE)
                .copied()
                .collect()
        } else {
            if !self.selected.is_empty() {
                p.actions.push(cmd("核对所选", "batch.review"));
                p.actions.push(cmd("清空选择", "batch.clear"));
            }
            if !self.rows.is_empty() {
                p.actions.push(cmd("选中本页", "batch.pick"));
                if self.renew {
                    p.actions.push(cmd("仅选即将到期", "batch.due"))
                } else {
                    for (op, label) in [
                        ("batch.finished", "仅选已播完"),
                        ("batch.invalid", "仅选许可失效"),
                        ("batch.failed", "仅选失败"),
                    ] {
                        if self.rows.iter().any(|c| Self::cleanup_group(&c.task, op)) {
                            p.actions.push(cmd(label, op));
                        }
                    }
                }
            }
            self.page_range().collect()
        };
        if self.page > 0 {
            p.actions
                .push(cmd("上一页", "batch.page").arg(self.page as i64 - 1))
        }
        if self.page + 1 < pages {
            p.actions
                .push(cmd("下一页", "batch.page").arg(self.page as i64 + 1))
        }
        for i in visible {
            let task = &self.rows[i].task;
            let selected = self.selected.contains(&i);
            let mut entry = Entry {
                title: if selected && !review {
                    format!("✓  {}", task.title)
                } else {
                    task.title.clone()
                },
                key: format!("{}/{}", task.id, task.version),
                flags: i32::from(selected && !review),
                meter: Some(RowMeter {
                    state: task.status.state,
                    fraction: transfers::fraction(task.status.bytes, task.status.total),
                }),
                transfer: Some(transfers::line(task, false, None, offline)),
                info: task.info.clone(),
                ..Default::default()
            };
            if !review {
                entry.actions.push(
                    cmd(if selected { "取消选择" } else { "选择" }, "batch.toggle").arg(i as i64),
                );
            }
            p.rows.push(entry)
        }
        if p.rows.is_empty() {
            p.rows.push(Entry {
                title: "暂无符合条件的下载".into(),
                info: "可返回下载管理查看任务状态。".into(),
                ..Default::default()
            })
        }
        p
    }
    fn progress(&self) -> Panel {
        let next = self
            .selected
            .first()
            .map(|&i| self.rows[i].task.title.as_str())
            .unwrap_or_default();
        Panel {
            title: self.title().into(),
            navigate: "batch".into(),
            value: transfers::fraction(self.done as i64, self.total as i64).into(),
            next: self.token.to_string(),
            note: format!(
                "已处理 {} / {} 本  ·  正在处理《{}》\n可随时停止后续操作，当前这本会处理完毕。",
                self.done, self.total, next
            ),
            ..Default::default()
        }
    }
    fn finish(mut self) -> Panel {
        let mut result = if self.renew {
            format!("已更新 {} 本许可", self.success)
        } else {
            format!("已移除 {} 本，约 {}", self.success, size(self.bytes))
        };
        let failed = self.done - self.success;
        if failed > 0 {
            result.push_str(&format!("  ·  {failed} 本未完成"))
        }
        if self.done < self.total {
            result.push_str(&format!(
                "  ·  已停止，剩余 {} 本未处理",
                self.total - self.done
            ))
        }
        if self.errors.is_empty() {
            self.errors.push(Entry {
                title: "已处理的项目可在下载管理中查看".into(),
                ..Default::default()
            });
        }
        Panel {
            title: self.title().into(),
            note: result,
            rows: self.errors,
            actions: vec![Cmd::new("返回下载管理", "transfers")],
            ..Default::default()
        }
    }
}

impl Reader {
    pub(super) fn download_batch(&mut self, op: &str, key: &str, arg: i64) -> Result<Panel> {
        let current = self.playing.as_ref().map(|s| s.album.item_id);
        let manager = self.downloads.as_ref().ok_or(SIGN_IN)?;
        let mut batch = if matches!(op, "batch.remove" | "batch.renew") {
            let renew = op == "batch.renew";
            Batch::new(renew, manager.candidates(renew, current)?)
        } else {
            if !self.batch.as_ref().is_some_and(|b| {
                b.token.to_string() == key && b.updated.elapsed() < Duration::from_secs(600)
            }) {
                return Err(STALE);
            }
            let mut b = self.batch.take().ok_or(STALE)?;
            if b.stage == Stage::Running {
                if op == "batch.stop" {
                    return Ok(b.finish());
                }
                if op != "batch.next" {
                    return Err(STALE);
                }
                let i = b.selected.pop_first().ok_or(STALE)?;
                let c = &b.rows[i];
                let item = c.task.id;
                let outcome = if current == Some(item) {
                    Err("正在收听，已跳过")
                } else {
                    manager.apply_candidate(c, b.renew)
                };
                self.discard_expired();
                if !self.active() {
                    return Err(SIGN_IN);
                }
                b.done += 1;
                match outcome {
                    Ok(()) => {
                        b.success += 1;
                        b.bytes = b.bytes.saturating_add(c.task.status.bytes);
                        if !b.renew
                            && self
                                .selected
                                .as_ref()
                                .is_some_and(|v| v.local && v.album.item_id == item)
                        {
                            self.selected = None;
                            self.edition = None;
                        }
                    }
                    Err(message) => {
                        if b.errors.len() < 50 {
                            b.errors.push(Entry {
                                title: c.task.title.clone(),
                                info: message.into(),
                                ..Default::default()
                            })
                        } else if b.errors.len() == 50 {
                            b.errors.push(Entry {
                                title: "其余项目请在下载管理中重新查看".into(),
                                ..Default::default()
                            })
                        }
                    }
                }
                if b.selected.is_empty() {
                    return Ok(b.finish());
                }
            } else {
                b.change(op, arg)?;
            }
            b
        };
        batch.token = Uuid::new_v4();
        batch.updated = Instant::now();
        let panel = if batch.stage == Stage::Running {
            batch.progress()
        } else {
            batch.panel(self.offline)
        };
        self.batch = Some(batch);
        Ok(panel)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn cleanup_matches_only_requested_states_and_skips_changed_positions() {
        let root = std::env::temp_dir().join(format!("audnext-batch-{}", Uuid::new_v4()));
        let conn = Arc::new(std::sync::Mutex::new(
            rusqlite::Connection::open_in_memory().unwrap(),
        ));
        let catalog =
            downloads::Catalog::open(conn.clone(), &root, "synthetic".into(), Uuid::new_v4())
                .unwrap();
        let manager = Manager::new(catalog, None).unwrap();
        for (state, position) in [(4, 5000), (4, 4500), (5, 0), (6, 0), (3, 0), (1, 0)] {
            conn.lock().unwrap().execute(
                "INSERT INTO downloads(item,version,title,credits,detail,state,queued,position,duration,until)
                 VALUES(?,?,'合成书目','','',?,1,?,5000,unixepoch()+3600)",
                rusqlite::params![Uuid::new_v4().to_string(),Uuid::new_v4().to_string(),state,position],
            ).unwrap();
        }
        let mut batch = Batch::new(false, manager.candidates(false, None).unwrap());
        assert_eq!(batch.rows.len(), 5);
        for (op, state) in [
            ("batch.invalid", 6),
            ("batch.failed", 5),
            ("batch.finished", 4),
        ] {
            batch.change(op, 0).unwrap();
            assert_eq!(batch.selected.len(), 1);
            assert_eq!(
                batch.rows[*batch.selected.first().unwrap()]
                    .task
                    .status
                    .state,
                state
            );
        }
        batch.change("batch.review", 0).unwrap();
        let review = batch.panel(true);
        assert_eq!(review.rows.len(), 1);
        assert_eq!(review.rows[0].transfer.as_ref().unwrap().listened, 10000);
        assert!(
            !review
                .actions
                .iter()
                .find(|a| a.action == "batch.start")
                .unwrap()
                .confirm
                .is_empty()
        );
        conn.lock()
            .unwrap()
            .execute(
                "UPDATE downloads SET position=3000 WHERE position=duration",
                [],
            )
            .unwrap();
        let item = &batch.rows[*batch.selected.first().unwrap()];
        assert!(manager.apply_candidate(item, false).is_err());
        assert_eq!(manager.catalog.count().unwrap(), 6);
        drop(manager);
        std::fs::remove_dir_all(root).unwrap();
    }
}
