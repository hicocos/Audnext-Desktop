//! Read the accounting tables in this profile. Never expose a batch body,
//! a receipt, a credential or a device identifier in a native panel.
use super::*;

#[derive(Default)]
pub(crate) struct Summary {
    pub waiting: i64,
    pub archived: i64,
    pub conflicts: i64,
    pub notes: i64,
    pub review: i64,
    pub skips: i64,
    pub changed: i64,
    pub rows: Vec<Issue>,
    pub more: bool,
}
pub(crate) struct Issue {
    pub title: String,
    pub detail: String,
    pub item: Uuid,
    pub finish: Option<String>,
}
impl Service {
    pub fn remember_name(&self, item: Uuid, title: &str) {
        let mut names = self.labels.lock().unwrap();
        if names.len() >= 256 && !names.contains_key(&item) {
            names.clear();
        }
        names.insert(item, title.chars().take(320).collect());
    }
    pub fn name(&self, item: Uuid) -> Option<String> {
        self.labels.lock().unwrap().get(&item).cloned()
    }
    pub fn owns_branch(&self, branch: Uuid, item: Uuid) -> Result<bool> {
        let db = self.log.store.0.lock().unwrap();
        db.query_row(
            "SELECT EXISTS(SELECT 1 FROM branches WHERE branch=? AND item=?)",
            [branch.to_string(), item.to_string()],
            |r| r.get(0),
        )
        .map_err(|_| DISK)
    }
    pub fn resolved(&self, branch: Uuid, result: &Value) -> Result<()> {
        self.log.store.resolve(&branch.to_string(), result)?;
        self.action(0, 0)
    }
    pub fn summary(&self, page: usize) -> Result<Summary> {
        const PAGE: usize = 16;
        let offset = page
            .checked_mul(PAGE)
            .and_then(|i| i64::try_from(i).ok())
            .ok_or(DISK)?;
        let db = self.log.store.0.lock().unwrap();
        let mut report = db
            .query_row(
                "SELECT
            (SELECT count(*) FROM events e JOIN branches b ON b.branch=e.branch WHERE b.blocked=0),
            (SELECT count(*) FROM events e JOIN branches b ON b.branch=e.branch WHERE b.blocked<>0),
            (SELECT count(*) FROM branches WHERE conflict IS NOT NULL),
            (SELECT count(*) FROM reader_notes WHERE pending=1),
            (SELECT count(*) FROM reader_notes WHERE pending=2),
            (SELECT count(*) FROM skip_rules WHERE state=1),
            (SELECT count(*) FROM skip_rules WHERE state=2)",
                [],
                |r| {
                    Ok(Summary {
                        waiting: r.get(0)?,
                        archived: r.get(1)?,
                        conflicts: r.get(2)?,
                        notes: r.get(3)?,
                        review: r.get(4)?,
                        skips: r.get(5)?,
                        changed: r.get(6)?,
                        ..Default::default()
                    })
                },
            )
            .map_err(|_| DISK)?;
        let mut query=db.prepare(
            "WITH issues AS (
                SELECT item,CASE
                    WHEN blocked<>0 THEN '已过补传期限，仅保留在本机'
                    WHEN decision IS NOT NULL THEN '正在确认所选位置'
                    WHEN conflict IS NOT NULL THEN '续听位置有冲突'
                    WHEN error IS NOT NULL THEN error
                    ELSE '收听事件等待上传' END AS reason,
                    CASE WHEN conflict IS NOT NULL THEN 0 WHEN blocked=1 THEN 4 WHEN error IS NOT NULL THEN 2 ELSE 3 END AS priority,NULL AS request
                FROM branches b WHERE error IS NOT NULL OR conflict IS NOT NULL OR EXISTS(SELECT 1 FROM events e WHERE e.branch=b.branch)
                UNION ALL SELECT item,CASE WHEN state=2 THEN '其他设备更改了片头片尾，请核对站点设置' ELSE '片头片尾等待同步' END,1,NULL
                    FROM skip_rules WHERE state IN (1,2)
                UNION ALL SELECT item,coalesce('完听待核对  ·  '||error,'待确认已听完  ·  等待整书结尾同步'),1,
                    CASE WHEN error IS NOT NULL THEN request END FROM pending_finishes
            )
            SELECT i.item,substr(d.title,1,320),reason,i.request FROM issues i LEFT JOIN downloads d ON i.item=d.item
            GROUP BY i.item,reason,i.request ORDER BY min(priority),i.item,reason LIMIT 17 OFFSET ?"
        ).map_err(|_|DISK)?;
        let mut rows = query.query([offset]).map_err(|_| DISK)?;
        while let Some(r) = rows.next().map_err(|_| DISK)? {
            if report.rows.len() == PAGE {
                report.more = true;
                break;
            }
            let item = r
                .get::<_, String>(0)
                .map_err(|_| DISK)?
                .parse()
                .map_err(|_| DISK)?;
            let title = r
                .get::<_, Option<String>>(1)
                .map_err(|_| DISK)?
                .or_else(|| self.name(item))
                .unwrap_or_else(|| "查看这本专辑".into());
            report.rows.push(Issue {
                item,
                title,
                detail: r.get(2).map_err(|_| DISK)?,
                finish: r.get(3).map_err(|_| DISK)?,
            });
        }
        Ok(report)
    }
}
