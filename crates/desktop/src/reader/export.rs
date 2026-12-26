//! Native pickers choose a destination. The UI holds only a short-lived token,
//! never an account dump, server-supplied filename or output path in a panel.
use super::{
    inbox::when,
    panels::{Command as Cmd, Entry, Panel},
    *,
};
use audnext_site::export::STALE;
use std::{path::Path, time::Instant};
use zeroize::Zeroizing;
const WRITE: &str = "无法保存文件，请检查文件名、目录权限和可用空间";
const EXPIRED: &str = "本次保存已取消或过期，请重新导出";

#[derive(Clone, Copy)]
pub(super) enum Format {
    Notes,
    Subtitles,
    Records(u32),
}
pub(super) struct Pending {
    data: Zeroizing<Vec<u8>>,
    format: Format,
    receipt: String,
    ticket: Uuid,
    created: Instant,
}
impl Pending {
    fn save(&self, target: &Path) -> Result<()> {
        let extension = match self.format {
            Format::Notes => "txt",
            Format::Subtitles => "srt",
            Format::Records(_) => "json",
        };
        if !target.is_absolute()
            || target.is_symlink()
            || !target
                .extension()
                .is_some_and(|v| v.eq_ignore_ascii_case(std::ffi::OsStr::new(extension)))
        {
            return Err("请使用系统建议的文件扩展名和普通文件路径");
        }
        let parent = target.parent().ok_or(WRITE)?;
        let part = parent.join(format!(".audnext-save-{}.tmp", Uuid::new_v4()));
        let mut output = File::options();
        output.write(true).create_new(true);
        #[cfg(unix)]
        {
            use std::os::unix::fs::OpenOptionsExt;
            output.mode(0o600);
        }
        let mut file = output.open(&part).map_err(|_| WRITE)?;
        let written = file.write_all(&self.data).and_then(|_| file.sync_all());
        drop(file);
        if written.and_then(|_| fs::rename(&part, target)).is_err() {
            let _ = fs::remove_file(part);
            return Err(WRITE);
        }
        Ok(())
    }
}

impl Reader {
    pub(super) fn choose_export(
        &mut self,
        data: Zeroizing<Vec<u8>>,
        format: Format,
        receipt: String,
    ) -> Panel {
        let ticket = Uuid::new_v4();
        self.export = Some(Pending {
            data,
            format,
            receipt,
            ticket,
            created: Instant::now(),
        });
        Panel {
            navigate: "save".into(),
            next: ticket.to_string(),
            value: if let Format::Records(page) = format {
                page.into()
            } else {
                0
            },
            flags: i32::from(matches!(format, Format::Subtitles)),
            ..Default::default()
        }
    }
    fn finish_export(&mut self, key: &str, value: &str) -> Result<Panel> {
        let pending = self.export.as_ref().ok_or(EXPIRED)?;
        if pending.ticket.to_string() != key {
            return Err(EXPIRED);
        }
        let pending = self.export.take().ok_or(EXPIRED)?;
        let message = if value.is_empty() {
            "已取消保存".into()
        } else {
            if pending.created.elapsed() > Duration::from_secs(300) || !self.active() {
                return Err(EXPIRED);
            }
            pending.save(Path::new(value))?;
            pending.receipt
        };
        Ok(Panel {
            navigate: "saved".into(),
            note: message,
            ..Default::default()
        })
    }

    pub(super) fn export_panel(&mut self, op: &str, key: &str, value: &str) -> Result<Panel> {
        if op == "export.save" {
            return self.finish_export(key, value);
        }
        self.export = None;
        let mut status = self.online(async |s| s.export_status().await)?;
        match op {
            "export" => {}
            "export.request" | "export.next" => {
                let prior = if op == "export.next" {
                    let (id, _) = status.ready()?;
                    if id.to_string() != key || !status.has_more {
                        return Err(STALE);
                    }
                    Some(id)
                } else {
                    if status.state != "none" {
                        return Err(STALE);
                    }
                    None
                };
                let created = self.online(async |s| s.request_export(prior).await)?;
                status = self.online(async |s| s.export_status().await)?;
                if status.export_id != Some(created) {
                    return Err(STALE);
                }
            }
            "export.volume" => {
                let (id, _) = status.ready()?;
                if id.to_string() != key {
                    return Err(STALE);
                }
                let v = self.online(async |s| s.export_volume(&status).await)?;
                let receipt = format!(
                    "已保存第 {} 卷  ·  {} 条进度  ·  {} 枚书签  ·  {} 条收听历史",
                    v.page, v.progress, v.bookmarks, v.history
                );
                return Ok(self.choose_export(v.data, Format::Records(v.page), receipt));
            }
            _ => return Err(INVALID_PAGE),
        }
        let mut p = Panel {
            title: "导出个人记录".into(),
            note: "只包含站点已同步的进度、书签和收听历史。请妥善保管导出的明文 JSON。".into(),
            actions: vec![
                Cmd::new("账号中心", "account"),
                Cmd::new("刷新状态", "export"),
                Cmd::new("检查同步状态", "sync.center"),
            ],
            ..Default::default()
        };
        let mut row = Entry::default();
        match status.state.as_str() {
            "none" => {
                row.title = "暂无可下载的导出文件".into();
                row.actions.push(
                    Cmd::new("申请导出", "export.request")
                        .confirm("请站点准备当前账号的进度、书签与收听历史？"),
                );
            }
            "queued" => {
                row.title = "站点正在准备记录".into();
                row.info = "可关闭此页继续收听，稍后刷新查看。".into();
            }
            "failed" => {
                row.title = "站点导出未完成".into();
                row.info = "请稍后再试，或联系站点管理员。".into();
            }
            "ready" => {
                let (id, page) = status.ready()?;
                row.title = format!("第 {page} 卷  ·  可下载");
                row.info = format!(
                    "有效至 {}",
                    when(status.expires_at.as_deref().ok_or(STALE)?)
                );
                row.actions
                    .push(Cmd::new("下载并另存", "export.volume").key(id));
                if status.has_more {
                    row.detail = "还有下一卷。请先保存本卷，生成后站点可能清理较早的文件。".into();
                    row.actions.push(
                        Cmd::new("申请下一卷", "export.next")
                            .key(id)
                            .confirm("确认已经保存本卷，并让站点继续准备下一卷？"),
                    );
                } else {
                    row.detail = "这是最后一卷。".into();
                }
            }
            _ => return Err(STALE),
        }
        p.rows.push(row);
        Ok(p)
    }
}
