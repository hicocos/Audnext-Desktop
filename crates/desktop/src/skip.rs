//! Guard the optimistic revision and the exact pending write in the profile's
//! SQLite database. Never hold its lock across a network operation.
use crate::progress::DISK;
use audnext_site::{Result, media::MediaReader, skip::Rule, sync};
use rusqlite::{OptionalExtension, params};
use std::sync::{Arc, Mutex};
use uuid::Uuid;

pub const CONFLICT: &str = "其他设备已修改跳过设置，已载入站点值，请核对后再保存";
pub const DISABLED: &str = "请先打开可播放的专辑";
const PENDING: i32 = 1;
const CHANGED: i32 = 2;
const LOCAL: i32 = 3;

#[repr(C)]
#[derive(Default, Clone, Copy, Debug, PartialEq)]
pub struct Info {
    pub revision: i64,
    pub intro: u32,
    pub outro: u32,
    // 0 confirmed, 1 queued, 2 conflicting remote, 3 older site / local only.
    pub state: i32,
}
impl Info {
    pub fn rule(&self) -> Rule {
        Rule {
            revision: self.revision,
            intro_seconds: self.intro,
            outro_seconds: self.outro,
        }
    }
}
pub type Database = Arc<Mutex<rusqlite::Connection>>;
#[derive(Clone)]
pub struct Store(pub Database);
impl Store {
    pub fn get(&self, id: Uuid) -> Result<Info> {
        let value = self
            .0
            .lock()
            .unwrap()
            .query_row(
                "SELECT revision,intro,outro,state FROM skip_rules WHERE item=?",
                [id.to_string()],
                |r| {
                    Ok(Info {
                        revision: r.get(0)?,
                        intro: r.get(1)?,
                        outro: r.get(2)?,
                        state: r.get(3)?,
                    })
                },
            )
            .optional()
            .map_err(|_| DISK)?
            .unwrap_or_default();
        value.rule().validate()?;
        Ok(value)
    }
    pub fn queue(&self, id: Uuid, value: Rule) -> Result<()> {
        value.validate()?;
        let current = self.get(id)?;
        if current.revision != value.revision {
            return Err(CONFLICT);
        }
        // Repeating an edit after an ambiguous response reuses its original key.
        if current.state == PENDING && current.rule() == value {
            return Ok(());
        }
        let n=self.0.lock().unwrap().execute(
            "INSERT INTO skip_rules(item,revision,intro,outro,state,request) VALUES(?,?,?,?,1,?)
             ON CONFLICT(item) DO UPDATE SET intro=excluded.intro,outro=excluded.outro,state=1,request=excluded.request
             WHERE skip_rules.revision=excluded.revision",
            params![id.to_string(),value.revision,value.intro_seconds,value.outro_seconds,Uuid::new_v4().to_string()]
        ).map_err(|_|DISK)?;
        if n != 1 {
            return Err(CONFLICT);
        }
        Ok(())
    }
    pub fn pending(&self) -> Result<Vec<Uuid>> {
        let db = self.0.lock().unwrap();
        let mut stmt = db
            .prepare("SELECT item FROM skip_rules WHERE state=1 ORDER BY rowid LIMIT 32")
            .map_err(|_| DISK)?;
        let ids = stmt
            .query_map([], |r| r.get::<_, String>(0))
            .map_err(|_| DISK)?;
        ids.map(|r| r.map_err(|_| DISK)?.parse().map_err(|_| DISK))
            .collect()
    }
    pub fn can_read(&self, id: Uuid) -> bool {
        self.get(id).is_ok_and(|v| v.state != PENDING)
    }

    // A concurrent read can never replace a local edit or roll back a newer
    // revision. A conflict stays visible until the user reviews it.
    pub fn accept(&self, id: Uuid, rule: Rule) -> Result<()> {
        rule.validate()?;
        self.0.lock().unwrap().execute(
            "INSERT INTO skip_rules(item,revision,intro,outro,state) VALUES(?,?,?,?,0)
             ON CONFLICT(item) DO UPDATE SET revision=excluded.revision,intro=excluded.intro,outro=excluded.outro,
             state=CASE WHEN skip_rules.state=2 THEN 2 ELSE 0 END
             WHERE skip_rules.state<>1 AND excluded.revision>=skip_rules.revision",
            params![id.to_string(),rule.revision,rule.intro_seconds,rule.outro_seconds]).map_err(|_|DISK)?;
        Ok(())
    }

    // Serialize pending writes on the journal worker, then compare the
    // request key again before publishing the reply.
    pub async fn reconcile(&self, s: &MediaReader<'_>, id: Uuid) -> Result<()> {
        let pending = self
            .0
            .lock()
            .unwrap()
            .query_row(
                "SELECT revision,intro,outro,request FROM skip_rules WHERE item=? AND state=1",
                [id.to_string()],
                |r| {
                    Ok((
                        Rule {
                            revision: r.get(0)?,
                            intro_seconds: r.get(1)?,
                            outro_seconds: r.get(2)?,
                        },
                        r.get::<_, String>(3)?,
                    ))
                },
            )
            .optional()
            .map_err(|_| DISK)?;
        if let Some((value, key)) = pending {
            let (rule, state) = match s.save_skip(id, value, key.parse().map_err(|_| DISK)?).await {
                Ok(rule) => (rule, 0),
                Err(sync::CHANGED) => (s.skip_rule(id).await?, CHANGED),
                Err(sync::MISSING | "站点拒绝访问" | "站点请求未成功，请核对站点和设备信息") => {
                    (value, LOCAL)
                }
                Err(e) => return Err(e),
            };
            let db = self.0.lock().unwrap();
            let changed=db.execute(
                "UPDATE skip_rules SET revision=?,intro=?,outro=?,state=?,request=NULL WHERE item=? AND request=?",
                params![rule.revision,rule.intro_seconds,rule.outro_seconds,state,id.to_string(),key]).map_err(|_|DISK)?;
            // A second edit may have replaced the first while its PUT was in
            // flight. Only an acknowledged write by this worker can advance
            // that unsent edit's base. A real conflict still needs review.
            if changed == 0 && state == 0 {
                db.execute(
                    "UPDATE skip_rules SET revision=? WHERE item=? AND state=1
                            AND revision=? AND request<>?",
                    params![rule.revision, id.to_string(), value.revision, key],
                )
                .map_err(|_| DISK)?;
            }
        }
        Ok(())
    }
}
