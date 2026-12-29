//! Public desktop updates use a dedicated client. No site credentials, LAN
//! exceptions, custom roots, device identifiers or media headers are inherited.
use super::*;
use serde::Serialize;

const FEED: &str = "https://api.github.com/repos/hicocos/Audnext-Desktop/releases/latest";
const FILES: &str = "https://github.com/hicocos/Audnext-Desktop/releases/download";
const CHECK: &str = "暂时无法检查更新，请检查网络或前往发布页";
const INVALID: &str = "更新信息异常，请前往正式发布页";
const DOWNLOAD: &str = "下载中断，请重试或前往发布页";
const SIZE: &str = "更新包大小不符，请重新下载";
const MAX_PACKAGE: u64 = 256 * 1024 * 1024;

fn version(v: &str) -> Option<[u32; 3]> {
    fn number(part: &str) -> Option<u32> {
        if part.len() > 9
            || (part.starts_with('0') && part.len() > 1)
            || !part.bytes().all(|c| c.is_ascii_digit())
        {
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

/// Compare GitHub tags and installed package versions using the same rules.
pub fn is_newer(tag: &str, current: &str) -> Option<bool> {
    Some(version(tag)? > version(current)?)
}

#[derive(Deserialize)]
struct Row {
    tag_name: String,
    draft: bool,
    prerelease: bool,
    body: Option<String>,
    assets: Vec<Asset>,
}

#[derive(Deserialize)]
struct Asset {
    name: String,
    state: String,
    browser_download_url: String,
    size: u64,
    digest: Option<String>,
}

#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "lowercase")]
pub enum Kind {
    Setup,
    Portable,
    Mac,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct Package {
    pub kind: Kind,
    pub tag: String,
    pub size: u64,
    pub sha256: String,
}

impl Package {
    pub fn filename(&self) -> String {
        let version = self.tag.trim_start_matches('v');
        let suffix = match self.kind {
            Kind::Setup => "Windows-x64-Setup.exe",
            Kind::Portable => "Windows-x64.zip",
            Kind::Mac => "macOS-arm64.zip",
        };
        format!("Audnext-Desktop-{version}-{suffix}")
    }

    pub fn valid(&self) -> bool {
        version(&self.tag).is_some()
            && (1..=MAX_PACKAGE).contains(&self.size)
            && self.sha256.len() == 64
            && self
                .sha256
                .bytes()
                .all(|c| c.is_ascii_hexdigit() && !c.is_ascii_uppercase())
    }

    fn url(&self) -> String {
        format!("{FILES}/{}/{}", self.tag, self.filename())
    }

    /// Follow only GitHub's HTTPS release asset redirects, without forwarding
    /// the feed validator or a Referer containing a temporary signed URL.
    pub async fn download(&self, mut write: impl FnMut(&[u8]) -> Result<()>) -> Result<()> {
        if !self.valid() {
            return Err(INVALID);
        }
        let client = client()?;
        let mut url = Url::parse(&self.url()).map_err(|_| INVALID)?;
        for _ in 0..5 {
            if !accepts(&url) {
                return Err(INVALID);
            }
            let mut response = client
                .get(url.clone())
                .header("Accept", "application/octet-stream")
                .send()
                .await
                .map_err(|_| DOWNLOAD)?;
            if response.status().is_redirection() {
                let location = response
                    .headers()
                    .get(reqwest::header::LOCATION)
                    .and_then(|v| v.to_str().ok())
                    .ok_or(INVALID)?;
                url = url.join(location).map_err(|_| INVALID)?;
                continue;
            }
            if response.status() != StatusCode::OK {
                return Err(DOWNLOAD);
            }
            if response
                .content_length()
                .is_some_and(|len| len != self.size)
            {
                return Err(SIZE);
            }
            let mut received = 0;
            while let Some(block) = response.chunk().await.map_err(|_| DOWNLOAD)? {
                received += block.len() as u64;
                if received > self.size {
                    return Err(SIZE);
                }
                write(&block)?;
            }
            return if received == self.size {
                Ok(())
            } else {
                Err(SIZE)
            };
        }
        Err(INVALID)
    }
}

fn accepts(url: &Url) -> bool {
    url.scheme() == "https"
        && url.port_or_known_default() == Some(443)
        && url.username().is_empty()
        && url.password().is_none()
        && matches!(
            url.host_str(),
            Some(
                "github.com"
                    | "release-assets.githubusercontent.com"
                    | "objects.githubusercontent.com"
                    | "github-releases.githubusercontent.com"
            )
        )
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Release {
    pub tag: String,
    pub notes: String,
    packages: Vec<Package>,
}

impl Release {
    pub fn valid(&self) -> bool {
        version(&self.tag).is_some()
            && self.notes.len() <= 4096
            && self.packages.len() <= 3
            && self.packages.iter().all(|p| {
                p.tag == self.tag
                    && p.valid()
                    && self.packages.iter().filter(|a| a.kind == p.kind).count() == 1
            })
    }

    pub fn package(&self, kind: Kind) -> Option<&Package> {
        self.packages.iter().find(|p| p.kind == kind)
    }

    pub fn newer_than(&self, installed: &str) -> bool {
        is_newer(&self.tag, installed) == Some(true)
    }
}

fn summary(body: &str) -> String {
    // Never embed raw HTML, download links, screenshots or a full markdown table.
    body.lines()
        .map(str::trim)
        .filter(|s| {
            !s.is_empty()
                && !s.starts_with(['#', '|', '!', '<', '[', '>'])
                && !s.contains("://")
                && !s.contains("](")
        })
        .filter(|s| {
            !s.chars().any(|c| {
                c.is_control() || matches!(c,'\u{202a}'..='\u{202e}'|'\u{2066}'..='\u{2069}')
            })
        })
        .take(5)
        .map(|s| s.replace(['*', '\x60'], "").replace("- ", "• "))
        .collect::<Vec<_>>()
        .join("\n")
        .chars()
        .take(480)
        .collect()
}

fn parse(data: &[u8]) -> Result<Release> {
    let row: Row = serde_json::from_slice(data).map_err(|_| INVALID)?;
    if row.draft || row.prerelease || version(&row.tag_name).is_none() {
        return Err(INVALID);
    }
    let mut packages = Vec::new();
    for kind in [Kind::Setup, Kind::Portable, Kind::Mac] {
        let mut package = Package {
            tag: row.tag_name.clone(),
            kind,
            size: 0,
            sha256: String::new(),
        };
        let name = package.filename();
        let mut items = row.assets.iter().filter(|asset| asset.name == name);
        let Some(asset) = items.next() else { continue };
        if items.next().is_some()
            || asset.state != "uploaded"
            || asset.browser_download_url != package.url()
        {
            return Err(INVALID);
        }
        package.sha256 = asset
            .digest
            .as_deref()
            .and_then(|s| s.strip_prefix("sha256:"))
            .ok_or(INVALID)?
            .into();
        package.size = asset.size;
        if !package.valid() {
            return Err(INVALID);
        }
        packages.push(package);
    }
    Ok(Release {
        tag: row.tag_name,
        notes: summary(row.body.as_deref().unwrap_or("")),
        packages,
    })
}

fn client() -> Result<Client> {
    Client::builder()
        .https_only(true)
        .redirect(reqwest::redirect::Policy::none())
        .connect_timeout(Duration::from_secs(9))
        .read_timeout(Duration::from_secs(25))
        .timeout(Duration::from_secs(600))
        .user_agent("Audnext-Desktop")
        .build()
        .map_err(|_| CHECK)
}

/// Only automatic checks use the validator. None denotes an unchanged release.
pub async fn check(etag: Option<&str>) -> Result<Option<(Release, String)>> {
    let mut request = client()?
        .get(FEED)
        .header("Accept", "application/vnd.github+json")
        .header("Cache-Control", "no-cache")
        .timeout(Duration::from_secs(15));
    let etag = etag
        .filter(|s| !s.is_empty() && s.len() <= 256 && s.bytes().all(|b| (32..127).contains(&b)));
    if let Some(tag) = etag {
        request = request.header(reqwest::header::IF_NONE_MATCH, tag);
    }
    let response = request.send().await.map_err(|_| CHECK)?;
    match response.status() {
        StatusCode::NOT_MODIFIED if etag.is_some() => return Ok(None),
        StatusCode::TOO_MANY_REQUESTS | StatusCode::FORBIDDEN => {
            return Err("GitHub 暂时限制访问，请稍后重试或打开发布页");
        }
        StatusCode::OK => {}
        _ => return Err(CHECK),
    }
    let validator = response
        .headers()
        .get(reqwest::header::ETAG)
        .and_then(|h| h.to_str().ok())
        .filter(|s| s.len() <= 256)
        .unwrap_or_default()
        .to_owned();
    let data = bytes(response, 1024 * 1024).await.map_err(|_| CHECK)?;
    Ok(Some((parse(&data)?, validator)))
}
#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn fixture() -> serde_json::Value {
        json!({
            "tag_name":"v0.10", "draft":false, "prerelease":false,
            "body":"可以在程序里更新。\n\n## 安装\n| 下载 | https://invalid |\n- 更快",
            "assets":[{
                "name":"Audnext-Desktop-0.10-Windows-x64-Setup.exe",
                "state":"uploaded", "size":956,
                "browser_download_url":format!("{FILES}/v0.10/Audnext-Desktop-0.10-Windows-x64-Setup.exe"),
                "digest":format!("sha256:{}", "fa".repeat(32))
            }]
        })
    }

    #[test]
    fn patch_release_is_offered_to_two_component_versions() {
        let data = fixture().to_string().replace("0.10", "0.9.1");
        let release = parse(data.as_bytes()).unwrap();
        assert!(release.valid());
        assert!(release.newer_than("0.9"));
        assert!(release.newer_than("0.9.0"));
        assert!(!release.newer_than("0.9.1"));
        assert!(!release.newer_than("0.10"));
        assert_eq!(
            release.package(Kind::Setup).unwrap().filename(),
            "Audnext-Desktop-0.9.1-Windows-x64-Setup.exe"
        );
    }

    #[test]
    fn one_exact_release_asset_with_a_github_digest() {
        let release = parse(fixture().to_string().as_bytes()).unwrap();
        assert!(release.valid() && release.newer_than("0.9.1"));
        assert_eq!(release.notes, "可以在程序里更新。\n• 更快");
        assert!(release.package(Kind::Portable).is_none());
        assert_eq!(release.package(Kind::Setup).unwrap().size, 956);
        for (path, value) in [
            ("/tag_name", json!("v0.10-rc1")),
            ("/tag_name", json!("v00.10")),
            ("/tag_name", json!("v0.10/../bad")),
            ("/draft", json!(true)),
            ("/prerelease", json!(true)),
            ("/assets/0/state", json!("open")),
            ("/assets/0/size", json!(0)),
            ("/assets/0/size", json!(MAX_PACKAGE + 1)),
            ("/assets/0/digest", json!(null)),
            ("/assets/0/digest", json!("sha256:deaf")),
            (
                "/assets/0/browser_download_url",
                json!("https://example.org/Audnext.exe"),
            ),
        ] {
            let mut changed = fixture();
            *changed.pointer_mut(path).unwrap() = value;
            assert!(parse(changed.to_string().as_bytes()).is_err(), "{path}");
        }
        let mut duplicate = fixture();
        duplicate["assets"]
            .as_array_mut()
            .unwrap()
            .push(fixture()["assets"][0].clone());
        assert!(parse(duplicate.to_string().as_bytes()).is_err());
    }

    #[test]
    fn redirects_never_pass_authority_to_an_arbitrary_download_host() {
        for host in [
            "github.com",
            "release-assets.githubusercontent.com",
            "objects.githubusercontent.com",
        ] {
            assert!(accepts(&Url::parse(&format!("https://{host}/x")).unwrap()));
        }
        for url in [
            "http://github.com/x",
            "https://github.com.evil.invalid/x",
            "https://github.com:444/x",
            "https://user@github.com/x",
            "https://github.com@localhost/x",
            "https://localhost/x",
            "https://raw.githubusercontent.com/x",
        ] {
            assert!(!accepts(&Url::parse(url).unwrap()), "{url}");
        }
    }

    #[tokio::test(flavor = "current_thread")]
    #[ignore = "queries the public repository without credentials"]
    async fn public_release_feed() {
        let (release, etag) = check(None).await.unwrap().unwrap();
        assert!(release.valid());
        assert!(release.package(Kind::Portable).is_some());
        assert!(release.package(Kind::Mac).is_some());
        println!("{} • {} packages", release.tag, release.packages.len());
        if !etag.is_empty() {
            let _ = check(Some(&etag)).await.unwrap();
        }
    }

    #[test]
    fn a_cached_minor_release_is_not_an_update_after_installation() {
        assert_eq!(is_newer("v0.9.3", "0.9.2"), Some(true));
        assert_eq!(is_newer("v0.9.3", "0.9.3"), Some(false));
        assert_eq!(is_newer("v0.9.2", "0.9.1"), Some(true));
        assert_eq!(is_newer("v0.9.2", "0.9.2"), Some(false));
        assert_eq!(is_newer("v0.2", "0.1.0"), Some(true));
        assert_eq!(is_newer("v0.2", "0.2.0"), Some(false));
        assert_eq!(is_newer("v0.1", "0.2"), Some(false));
        assert_eq!(is_newer("v0.2.1", "0.2.0"), Some(true));
        assert_eq!(is_newer("v0.2-rc1", "0.2.0"), None);
    }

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
