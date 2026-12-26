//! Read only the book identifier and optional coordinates from a shared URL.
//! The URL itself is never fetched, sent as search text, or used for sign-in.
use super::{Result, Uuid, origin};
const INVALID: &str = "请粘贴有效的 Audnext 书籍链接";
const OTHER: &str = "链接来自另一站点，请先登录对应站点";

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct BookLink {
    pub item: Uuid,
    pub position: Option<(i64, Uuid)>,
}

fn uuid(raw: &str) -> Result<Uuid> {
    let id = Uuid::parse_str(raw).map_err(|_| INVALID)?;
    if id.is_nil() || !raw.eq_ignore_ascii_case(&id.hyphenated().to_string()) {
        return Err(INVALID);
    }
    Ok(id)
}

impl BookLink {
    pub fn parse(input: &str, current: &str) -> Result<Self> {
        if input.len() > 3000 {
            return Err(INVALID);
        }
        let mut lines = input.lines().map(str::trim).filter(|s| s.contains("://"));
        let raw = lines.next().ok_or(INVALID)?;
        if lines.next().is_some() || raw.contains(['\\', '@']) || raw.chars().any(char::is_control)
        {
            return Err(INVALID);
        }
        let (page, fragment) = raw.split_once("#/reader/book/").ok_or(INVALID)?;
        let base = page
            .strip_suffix("/app/")
            .or_else(|| page.strip_suffix("/app"))
            .unwrap_or(page);
        if base.starts_with("https://") {
            if origin(base).map_err(|_| INVALID)? != current {
                return Err(OTHER);
            }
        } else if !current.starts_with("http://")
            || base.strip_suffix('/').unwrap_or(base) != current
        {
            // Plain HTTP is only available inside a pre-authorized LAN session.
            return Err(OTHER);
        }
        let (item, position) = if let Some((item, query)) = fragment.split_once('?') {
            let (time, version) = query
                .strip_prefix("at_ms=")
                .and_then(|s| s.split_once("&version="))
                .ok_or(INVALID)?;
            if !(1..=16).contains(&time.len()) || !time.bytes().all(|v| v.is_ascii_digit()) {
                return Err(INVALID);
            }
            let at = time.parse::<i64>().map_err(|_| INVALID)?;
            if at > 9_007_199_254_740_991 {
                return Err(INVALID);
            }
            (item, Some((at, uuid(version)?)))
        } else {
            (fragment, None)
        };
        Ok(Self {
            item: uuid(item)?,
            position,
        })
    }
    pub fn target(&self, version: Option<Uuid>, duration: i64) -> Result<Option<i64>> {
        match self.position {
            None => Ok(None),
            Some((at, v)) if Some(v) == version && (0..duration).contains(&at) => Ok(Some(at)),
            _ => Err("分享位置已失效，仍可从本书进度收听"),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn android_and_web_links_are_origin_and_version_bound() {
        let here = "https://books.example";
        let item = Uuid::new_v4();
        let version = Uuid::new_v4();
        let path = format!("#/reader/book/{item}?at_ms=789&version={version}");
        let link = BookLink::parse(
            &format!("推荐阅读\nhttps://Books.Example:443/app/{path}"),
            here,
        )
        .unwrap();
        assert_eq!(link.item, item);
        assert_eq!(link.target(Some(version), 790), Ok(Some(789)));
        assert!(link.target(Some(version), 789).is_err());
        assert!(link.target(Some(item), 790).is_err());
        for invalid in [
            format!("https://books.example.evil/app/{path}"),
            format!("https://user@books.example/{path}"),
            format!("{here}/app/?secret=1{path}"),
            format!("{here}/{path}&at_ms=7"),
            format!("{here}/{path}\n{here}/{path}"),
            format!("http://books.example/{path}"),
        ] {
            assert!(BookLink::parse(&invalid, here).is_err());
        }
        assert_eq!(
            BookLink::parse(&format!("{here}/#/reader/book/{item}"), here)
                .unwrap()
                .position,
            None
        );
    }
}
