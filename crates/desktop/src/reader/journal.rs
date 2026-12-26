//! Daily goals are personal to this installation. Synced and local totals
//! are presented separately: server commit time and device play time can differ.
use super::{
    library::duration,
    panels::{Command as Cmd, Entry, Panel},
    *,
};
use audnext_site::library::Activity;
use time::{Date, OffsetDateTime, UtcOffset};

const GOAL: &str = "listening.goal";
const CHOICES: [u32; 9] = [0, 10, 15, 20, 30, 45, 60, 90, 120];
const INVALID: &str = "未能读取收听足迹，请刷新后重试";
const CALENDAR: i32 = 31;
const HOURLY: i32 = 32;

struct Report {
    days: u32,
    local: bool,
    start: Date,
    total: i64,
    books: i64,
    previous: Option<i64>,
    series: Vec<Activity>,
    comparison: Vec<Activity>,
    top: Vec<Activity>,
}

fn checked_date(raw: &str) -> Result<Date> {
    let mut parts = raw.split('-');
    let date = Date::from_calendar_date(
        parts.next().and_then(|v| v.parse().ok()).ok_or(INVALID)?,
        parts
            .next()
            .and_then(|v| v.parse::<u8>().ok())
            .and_then(|n| n.try_into().ok())
            .ok_or(INVALID)?,
        parts.next().and_then(|v| v.parse().ok()).ok_or(INVALID)?,
    )
    .map_err(|_| INVALID)?;
    if date.to_string() != raw {
        return Err(INVALID);
    }
    Ok(date)
}
fn button_duration(ms: i64) -> String {
    match ms / 60000 {
        _ if ms == 0 => "—".into(),
        0 => "<1 分".into(),
        m if m < 60 => format!("{m} 分"),
        m => format!("{}:{:02}", m / 60, m % 60),
    }
}
fn choice(minutes: u32) -> String {
    if minutes == 0 {
        "关闭".into()
    } else {
        format!("{minutes} 分钟")
    }
}
fn format_delta(total: i64, previous: i64) -> String {
    let delta = total - previous;
    if delta.abs() < 1000 {
        "与上期同期持平".into()
    } else {
        format!(
            "较上期同期{} {}",
            if delta > 0 { "多听" } else { "少听" },
            duration(delta.abs())
        )
    }
}

impl Reader {
    fn report(&mut self, local: bool, days: u32) -> Result<Report> {
        if !local {
            let r = self.online(async |s| s.listening(days, "Asia/Shanghai").await)?;
            if r.totals.listened_ms < 0
                || r.previous.as_ref().is_some_and(|v| v.listened_ms < 0)
                || r.series
                    .iter()
                    .chain(&r.previous_series)
                    .chain(&r.top)
                    .any(|v| v.listened_ms < 0)
                || (days == 1 && r.series.len() > 24)
                || (days != 1 && r.series.len() != days as usize)
            {
                return Err(INVALID);
            }
            return Ok(Report {
                days,
                local,
                start: checked_date(&r.start_date)?,
                total: r.totals.listened_ms,
                books: r.totals.books.into(),
                previous: r.previous.map(|v| v.listened_ms),
                series: r.series,
                comparison: r.previous_series,
                top: r.top,
            });
        }
        let t = self
            .sync
            .as_ref()
            .ok_or(SIGN_IN)?
            .local_listening(days.into())?;
        let today = OffsetDateTime::now_utc()
            .to_offset(UtcOffset::from_hms(8, 0, 0).map_err(|_| INVALID)?)
            .date();
        let start = today - time::Duration::days(i64::from(days) - 1);
        let series = (0..days)
            .map(|i| {
                let date = (start + time::Duration::days(i.into())).to_string();
                let (ms, n) = t
                    .days
                    .iter()
                    .find(|(d, _, _)| d == &date)
                    .map_or((0, 0), |(_, ms, n)| (*ms, *n));
                Activity {
                    listened_ms: ms.max(0),
                    books: n as u32,
                    title: String::new(),
                    label: date,
                    item_id: None,
                }
            })
            .collect();
        Ok(Report {
            days,
            local,
            start,
            total: t.total,
            books: t.count,
            previous: None,
            series,
            comparison: vec![],
            top: vec![],
        })
    }
    pub(super) fn journal(&mut self, op: &str, key: &str, arg: i64) -> Result<Panel> {
        let goal = self
            .preference(GOAL)?
            .parse::<u32>()
            .ok()
            .filter(|g| CHOICES.contains(g))
            .unwrap_or_default();
        let local = op == "local.days" || (op.starts_with("goal") && key.starts_with("local"));
        let action = if local { "local.days" } else { "listen" };
        let days = if matches!(arg, 1 | 7 | 30) {
            arg as u32
        } else if local {
            30
        } else {
            7
        };
        let source = if local { "local" } else { "site" };
        if op == "goal" {
            let choices = CHOICES
                .iter()
                .map(|&v| {
                    Cmd::new(
                        &format!("{}{}", if goal == v { "✓ " } else { "" }, choice(v)),
                        "goal.set",
                    )
                    .key(format!("{source}/{v}"))
                    .arg(days.into())
                })
                .collect();
            return Ok(Panel {
                title: "每日收听目标".into(),
                note: "按实际听时统计。目标只保存在这台设备上，达标后可继续收听。".into(),
                actions: vec![Cmd::new("返回足迹", action).arg(days.into())],
                rows: vec![Entry {
                    title: if goal == 0 {
                        "未设置目标".into()
                    } else {
                        format!("每天 {}", choice(goal))
                    },
                    info: "同步与本机日历使用同一目标。设置不影响站点积分任务。".into(),
                    actions: choices,
                    ..Default::default()
                }],
                ..Default::default()
            });
        }
        let goal = if op == "goal.set" {
            let (origin, n) = key.split_once('/').ok_or(INVALID)?;
            let n = n.parse::<u32>().map_err(|_| INVALID)?;
            if origin != source || !CHOICES.contains(&n) {
                return Err(INVALID);
            }
            self.prefer(GOAL, &n.to_string())?;
            n
        } else {
            goal
        };
        let report = self.report(local, days)?;
        let mut p = report.render(goal)?;
        if !self.offline {
            p.actions.push(
                Cmd::new(
                    if local {
                        "查看同步足迹"
                    } else {
                        "查看本机足迹"
                    },
                    if local { "listen" } else { "local.days" },
                )
                .arg(days.into()),
            );
        }
        p.actions.push(
            Cmd::new(
                if goal == 0 {
                    "设置目标"
                } else {
                    "调整目标"
                },
                "goal",
            )
            .key(source)
            .arg(days.into()),
        );
        self.discovery.visible.clear();
        for (index, book) in report.top.iter().take(5).enumerate() {
            let mut row = Entry {
                title: format!("{}  ·  {}", index + 1, book.title),
                info: duration(book.listened_ms),
                ..Default::default()
            };
            if let Some(id) = book.item_id.filter(|id| !id.is_nil()) {
                self.discovery.visible.push(id);
                row.actions
                    .push(Cmd::new("打开专辑", "discover.open").key(id));
            }
            p.rows.push(row);
        }
        Ok(p)
    }
}
impl Report {
    fn render(&self, goal: u32) -> Result<Panel> {
        let action = if self.local { "local.days" } else { "listen" };
        let hourly = self.days == 1 && !self.local;
        let target = i64::from(goal) * 60000;
        let current = if hourly {
            self.total
        } else {
            self.series.last().map_or(0, |v| v.listened_ms)
        };
        let mut p = Panel {
            title: if self.local {
                "本机收听足迹".into()
            } else {
                "同步收听足迹".into()
            },
            note: if self.local {
                "仅统计本机实际播放，保留最近 30 天。按北京时间分日。".into()
            } else {
                "站点按同步时间统计  ·  北京时间  ·  点选格子查看明细".into()
            },
            actions: vec![
                Cmd::new("今天", action).arg(1),
                Cmd::new("近 7 天", action).arg(7),
                Cmd::new("近 30 天", action).arg(30),
            ],
            flags: if hourly { HOURLY } else { CALENDAR },
            value: if hourly {
                0
            } else {
                self.start.weekday().number_days_from_monday().into()
            },
            ..Default::default()
        };
        let mut title = format!("今天已听 {}", duration(current));
        if goal > 0 {
            title.push_str(&format!("  ·  每日目标 {goal} 分钟"));
            if current >= target {
                title.push_str("，已达标");
            } else {
                title.push_str(&format!("，还差 {}", duration(target - current)));
            }
        }
        let mut info = if self.days == 1 {
            format!("共 {} 本", self.books)
        } else {
            let active = self.series.iter().filter(|v| v.listened_ms > 0).count();
            let mut s = format!(
                "近 {} 天累计 {}  ·  {} 本  ·  {} 天有收听",
                self.days,
                duration(self.total),
                self.books,
                active
            );
            if target > 0 {
                let n = self
                    .series
                    .iter()
                    .filter(|v| v.listened_ms >= target)
                    .count();
                s.push_str(&format!("  ·  {n} 天达标"));
            }
            s
        };
        if let Some(previous) = self.previous {
            info.push_str(&format!("  ·  {}", format_delta(self.total, previous)));
        }
        p.rows.push(Entry {
            title,
            info,
            ..Default::default()
        });
        let peak = self
            .series
            .iter()
            .map(|v| v.listened_ms)
            .max()
            .unwrap_or_default()
            .max(1);
        for (index, v) in self.series.iter().enumerate() {
            let ms = v.listened_ms;
            let date = self
                .start
                .checked_add(time::Duration::days(index as i64))
                .ok_or(INVALID)?;
            let label = if hourly {
                v.label.clone()
            } else {
                format!("{:02}/{:02}", u8::from(date.month()), date.day())
            };
            let date = if hourly {
                format!("{} {}", self.start, label)
            } else {
                date.to_string()
            };
            let reached = !hourly && target > 0 && ms >= target;
            let mut detail = format!("{}  ·  {}  ·  {} 本", date, duration(ms), v.books);
            if reached {
                detail.push_str("  ·  目标达成");
            }
            if let Some(before) = self.comparison.get(index) {
                detail.push_str(&format!("  ·  {}", format_delta(ms, before.listened_ms)));
            }
            p.rows.push(Entry {
                title: label,
                info: format!("{}{}", if reached { "✓ " } else { "" }, button_duration(ms)),
                detail,
                at: if ms == 0 {
                    0
                } else {
                    (i128::from(ms) * 100 / i128::from(peak)).max(1) as i64
                },
                flags: p.flags,
                ..Default::default()
            });
        }
        Ok(p)
    }
}
