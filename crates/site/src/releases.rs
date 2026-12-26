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
    let parts = v
        .trim_start_matches('v')
        .split('.')
        .map(str::parse)
        .collect::<std::result::Result<Vec<u32>, _>>()
        .ok()?;
    parts.try_into().ok()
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
