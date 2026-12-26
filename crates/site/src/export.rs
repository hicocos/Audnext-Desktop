//! Read a single, authenticated export volume. Validate the envelope and
//! bounded record counts while keeping the site's original JSON byte-for-byte.
use super::*;
use cookie::time::format_description::well_known::Rfc3339;
use reqwest::{Method, header::CONTENT_TYPE};
use serde_json::value::RawValue;
use zeroize::Zeroizing;

const INVALID: &str = "导出内容不完整，或与当前账号、卷号不符";
pub const STALE: &str = "导出状态已变化，请刷新后再试";

#[derive(Deserialize)]
pub struct Status {
    pub state: String,
    pub export_id: Option<Uuid>,
    pub expires_at: Option<String>,
    pub page_number: Option<u32>,
    #[serde(default)]
    pub has_more: bool,
}
impl Status {
    pub fn ready(&self) -> Result<(Uuid, u32)> {
        if self.state != "ready"
            || self
                .expires_at
                .as_deref()
                .and_then(|s| OffsetDateTime::parse(s, &Rfc3339).ok())
                .is_none_or(|until| until <= OffsetDateTime::now_utc())
        {
            return Err(STALE);
        }
        Ok((
            self.export_id.filter(|id| !id.is_nil()).ok_or(STALE)?,
            self.page_number.filter(|&n| n > 0).ok_or(STALE)?,
        ))
    }
}
pub struct Volume {
    pub data: Zeroizing<Vec<u8>>,
    pub page: u32,
    pub progress: usize,
    pub bookmarks: usize,
    pub history: usize,
}

fn count_records<'de, D: serde::Deserializer<'de>>(
    source: D,
) -> std::result::Result<usize, D::Error> {
    struct Records;
    impl<'de> serde::de::Visitor<'de> for Records {
        type Value = usize;
        fn expecting(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
            f.write_str("an array of at most 2000 records")
        }
        fn visit_seq<A: serde::de::SeqAccess<'de>>(
            self,
            mut a: A,
        ) -> std::result::Result<usize, A::Error> {
            let mut count = 0;
            while let Some(row) = a.next_element::<&'de RawValue>()? {
                count += 1;
                if count > 2000 || !row.get().starts_with('{') {
                    return Err(serde::de::Error::custom(INVALID));
                }
            }
            Ok(count)
        }
    }
    source.deserialize_seq(Records)
}
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Contents {
    format_version: u32,
    user_id: Uuid,
    page_number: u32,
    has_more: bool,
    #[serde(deserialize_with = "count_records")]
    progress: usize,
    #[serde(deserialize_with = "count_records")]
    bookmarks: usize,
    #[serde(deserialize_with = "count_records")]
    history: usize,
}
fn verify(data: Zeroizing<Vec<u8>>, owner: Uuid, page: u32, more: bool) -> Result<Volume> {
    let c: Contents = serde_json::from_slice(&data).map_err(|_| INVALID)?;
    if c.format_version != 1 || c.user_id != owner || c.page_number != page || c.has_more != more {
        return Err(INVALID);
    }
    let (progress, bookmarks, history) = (c.progress, c.bookmarks, c.history);
    Ok(Volume {
        data,
        page,
        progress,
        bookmarks,
        history,
    })
}
impl Session {
    pub async fn export_status(&mut self) -> Result<Status> {
        self.get("me/export", &[]).await
    }
    pub async fn request_export(&mut self, prior: Option<Uuid>) -> Result<Uuid> {
        #[derive(Deserialize)]
        struct Ticket {
            export_id: Uuid,
        }
        let path = prior.map_or_else(|| "me/export".into(), |v| format!("me/export/{v}/next"));
        let ticket: Ticket = read(
            self.change(Method::POST, &path, StatusCode::ACCEPTED)
                .await?,
        )
        .await?;
        if ticket.export_id.is_nil() {
            return Err(INVALID);
        }
        Ok(ticket.export_id)
    }
    pub async fn export_volume(&mut self, status: &Status) -> Result<Volume> {
        let (id, page) = status.ready()?;
        let response = self
            .change(Method::GET, &format!("me/export/{id}"), StatusCode::OK)
            .await?;
        if !response
            .headers()
            .get(CONTENT_TYPE)
            .and_then(|v| v.to_str().ok())
            .and_then(|s| s.split(';').next())
            .is_some_and(|s| s.trim().eq_ignore_ascii_case("application/json"))
        {
            return Err(INVALID);
        }
        let data = Zeroizing::new(bytes(response, 16 * 1024 * 1024).await?);
        verify(data, self.identity().1, page, status.has_more)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn volume_is_bound_to_the_user_and_page_and_not_reencoded() {
        let owner = Uuid::new_v4();
        let bytes = Zeroizing::new(
            format!(
                r#"{{"user_id": "{owner}", "format_version":1, "page_number":3, "has_more":false,
            "progress":[], "bookmarks":[{{"note":"line 1\nline 2"}}], "history":[]}}"#
            )
            .into_bytes(),
        );
        let volume = verify(bytes.clone(), owner, 3, false).unwrap();
        assert_eq!(volume.bookmarks, 1);
        assert_eq!(volume.data.as_slice(), bytes.as_slice());
        assert!(verify(bytes.clone(), Uuid::new_v4(), 3, false).is_err());
        assert!(verify(bytes.clone(), owner, 1, false).is_err());
        assert!(verify(bytes, owner, 3, true).is_err());
    }
}
