//! Desktop shortcuts are local to this account. A preference may only select
//! one of the fixed destinations below, never an arbitrary panel operation.
use super::{
    panels::{Command as Cmd, Entry, Panel},
    *,
};

const KEY: &str = "home.actions";
const CHANGED: &str = "快捷入口已变化，请重新打开设置";
const DEFAULT: &[&str] = &["favorites", "lists", "marks", "history"];
const LINKS: &[(&str, &str, &str, i64)] = &[
    ("favorites", "收藏", "section", 0),
    ("lists", "书单", "lists", 0),
    ("marks", "书签", "notebook", 0),
    ("history", "历史", "recent", 0),
    ("journal", "足迹", "local.days", 30),
    ("downloads", "下载", "section", 3),
    ("inProgress", "在听", "section", 1),
    ("stats", "统计", "listen", 7),
    ("sync", "同步", "sync.center", 0),
    ("discover", "发现", "discover", 0),
    ("playback", "播放", "playback", 0),
    ("messages", "消息", "inbox", 0),
    ("servers", "账号", "account", 0),
    ("preferences", "设置", "tools", 0),
];

fn choices(raw: &str) -> Vec<&'static str> {
    let Ok(values) = serde_json::from_str::<Vec<String>>(raw) else {
        return DEFAULT.to_vec();
    };
    let mut list = Vec::new();
    for key in values {
        if let Some(&(id, ..)) = LINKS.iter().find(|link| link.0 == key)
            && !list.contains(&id)
        {
            list.push(id);
            if list.len() == 4 {
                break;
            }
        }
    }
    list
}

impl Reader {
    pub(super) fn home_shortcuts(&mut self, op: &str, key: &str, arg: i64) -> Result<Panel> {
        let mut ids = choices(&self.preference(KEY)?);
        if op == "home.links" {
            let actions = ids
                .iter()
                .filter_map(|&id| {
                    let &(_, label, target, arg) = LINKS.iter().find(|l| l.0 == id)?;
                    Some(Cmd::new(label, target).key(id).arg(arg))
                })
                .collect();
            return Ok(Panel {
                actions,
                ..Default::default()
            });
        }
        if op != "home.edit" {
            match op {
                "home.reset" => ids = DEFAULT.to_vec(),
                "home.clear" => ids.clear(),
                "home.add" if ids.len() < 4 && !ids.contains(&key) => {
                    let &(id, ..) = LINKS.iter().find(|l| l.0 == key).ok_or(CHANGED)?;
                    ids.push(id);
                }
                "home.remove" | "home.left" | "home.right" => {
                    let i = usize::try_from(arg).map_err(|_| CHANGED)?;
                    if ids.get(i) != Some(&key) {
                        return Err(CHANGED);
                    }
                    match op {
                        "home.remove" => {
                            ids.remove(i);
                        }
                        "home.left" if i > 0 => ids.swap(i, i - 1),
                        "home.right" if i + 1 < ids.len() => ids.swap(i, i + 1),
                        _ => return Err(CHANGED),
                    }
                }
                _ => return Err(CHANGED),
            }
            self.prefer(KEY, &serde_json::to_string(&ids).map_err(|_| STORAGE)?)?;
        }
        let mut p = Panel {
            title: "首页快捷入口".into(),
            note: format!(
                "已选 {} / 4  ·  仅保存在本机当前账号，修改后立即生效。{}",
                ids.len(),
                if ids.len() == 4 {
                    "移除一个入口后即可添加其他选项。"
                } else {
                    ""
                }
            ),
            actions: vec![Cmd::new("恢复默认", "home.reset")],
            ..Default::default()
        };
        if !ids.is_empty() {
            p.actions.push(
                Cmd::new("全部隐藏", "home.clear")
                    .confirm("隐藏首页快捷入口？可在「我的收听」中重新添加。"),
            )
        }
        let mut add = vec![];
        for &(id, label, _, _) in LINKS {
            if !ids.contains(&id) {
                add.push(Cmd::new(label, "home.add").key(id))
            }
        }
        for (i, &id) in ids.iter().enumerate() {
            let &(_, label, ..) = LINKS.iter().find(|l| l.0 == id).ok_or(CHANGED)?;
            let cmd = |title: &str, op: &str| Cmd::new(title, op).key(id).arg(i as i64);
            let mut actions = vec![];
            if i > 0 {
                actions.push(cmd("左移", "home.left"))
            }
            if i + 1 < ids.len() {
                actions.push(cmd("右移", "home.right"))
            }
            actions.push(cmd("移除", "home.remove"));
            p.rows.push(Entry {
                title: format!("{}   {label}", i + 1),
                actions,
                ..Default::default()
            });
        }
        if ids.len() < 4 {
            p.rows.push(Entry {
                title: "添加入口".into(),
                actions: add,
                ..Default::default()
            });
        } else {
            p.rows.push(Entry {
                title: "还可选择".into(),
                info: add
                    .iter()
                    .map(|a| a.label.as_str())
                    .collect::<Vec<_>>()
                    .join("  ·  "),
                ..Default::default()
            });
        }
        Ok(p)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn shortcuts_preserve_empty_order_and_reject_unknown_destinations() {
        assert_eq!(choices(""), DEFAULT);
        assert!(choices("[]").is_empty());
        assert_eq!(
            choices(r#"["stats","stats","account.logout","marks","servers","lists","downloads"]"#),
            ["stats", "marks", "servers", "lists"]
        );
    }
}
