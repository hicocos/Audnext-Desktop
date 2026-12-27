//! Checks use a separate unauthenticated client. No site URL, cookie,
//! library identifier or device registration is sent to the release host.
use super::*;
const CHECK: &str = "暂时无法检查桌面版更新，请稍后重试";
#[derive(Deserialize)]
struct Release {
    tag_name: String,
    draft: bool,
    prerelease: bool,
}
fn version(v: &str) -> Option<[u32; 3]> {
    fn number(part: &str) -> Option<u32> {
        if !part.bytes().all(|c| c.is_ascii_digit()) {
            return None;
        }
        part.parse().ok()
    }
    let mut parts = v.strip_prefix('v').unwrap_or(v).split('.');
    let major = number(parts.next()?)?;
    let minor = number(parts.next()?)?;
    let patch = number(parts.next().unwrap_or("0"))?;
    parts.next().is_none().then_some([major, minor, patch])
}
pub async fn newer(current: &str) -> Result<Option<String>> {
    let client = Client::builder()
        .https_only(true)
        .redirect(reqwest::redirect::Policy::none())
        .timeout(Duration::from_secs(5))
        .user_agent("Audnext-Desktop")
        .build()
        .map_err(|_| CHECK)?;
    let r = client
        .get("https://api.github.com/repos/hicocos/Audnext-Desktop/releases/latest")
        .send()
        .await
        .map_err(|_| CHECK)?;
    if r.status() == StatusCode::NOT_FOUND {
        return Ok(None);
    }
    if !r.status().is_success() {
        return Err(CHECK);
    }
    let release: Release = read(r).await.map_err(|_| CHECK)?;
    if !release.draft
        && !release.prerelease
        && version(&release.tag_name).ok_or(CHECK)? > version(current).ok_or(CHECK)?
    {
        return Ok(Some(release.tag_name));
    }
    Ok(None)
}

#[cfg(test)]
mod tests {
    use super::version;

    #[test]
    fn public_minor_tags_and_cargo_versions_compare_numerically() {
        assert_eq!(version("v0.1"), Some([0, 1, 0]));
        assert_eq!(version("0.1.0"), version("0.1"));
        assert!(version("v0.1") > version("0.0.12"));
        assert!(version("v0.1.1") > version("0.1"));
        assert!(version("v0.10") > version("v0.2.9"));
        for invalid in ["v1", "0.1.", "1.+2", "vv0.1", "v0.1-rc1", "0.1.0.1"] {
            assert_eq!(version(invalid), None);
        }
    }
}
