//! Render plain text only. Keep the validated media timeline separate from UI rows.
use crate::playback::{Timeline, Track};
use audnext_site::{
    Result,
    media::{Album, Layout, Person},
};
use std::io::Cursor;
use uuid::Uuid;

#[derive(Clone)]
pub(crate) struct Edition {
    pub item: Uuid,
    pub layout: Layout,
}

pub(crate) struct Detail {
    pub title: String,
    pub credits: String,
    pub description: String,
    pub tracks: Vec<(String, i64, i64)>,
    pub key: String,
    pub target: i64,
    pub duration: i64,
    pub unavailable: &'static str,
}

pub(crate) fn timeline(layout: &Layout) -> Result<Timeline> {
    if layout.media_version_id.is_nil()
        || layout.tracks.iter().any(|t| t.track_id.is_nil())
        || layout.duration_ms > 9_007_199_254_740_991
    {
        return Err("音轨信息无效");
    }
    Timeline::new(
        layout.media_version_id.as_u128(),
        layout.duration_ms,
        layout
            .tracks
            .iter()
            .map(|t| Track {
                id: t.track_id.as_u128(),
                offset_ms: t.offset_ms,
                duration_ms: t.duration_ms,
            })
            .collect(),
    )
    .ok_or("音轨时间轴不连续")
}

fn plain(input: &str) -> String {
    let decoded = html_escape::decode_html_entities(input);
    let breaks = decoded
        .replace("\r\n", "\n")
        .replace("\\r\\n", "\n")
        .replace("\\n", "\n")
        .replace("[br]", "\n");
    let mut out = String::new();
    let mut iter = breaks.chars().peekable();
    while let Some(ch) = iter.next() {
        if ch == '<'
            && iter
                .peek()
                .is_some_and(|c| c.is_ascii_alphabetic() || matches!(c, '/' | '!'))
        {
            let tag: String = iter.by_ref().take_while(|c| *c != '>').collect();
            let name = tag
                .trim()
                .trim_start_matches('/')
                .split([' ', '/'])
                .next()
                .unwrap_or("")
                .to_ascii_lowercase();
            if matches!(name.as_str(), "br" | "p" | "li" | "div") && !out.ends_with('\n') {
                out.push('\n');
            }
        } else if ch != '\0' {
            out.push(ch);
        }
    }
    out.trim().to_string()
}

pub(crate) fn milliseconds(raw: &str) -> Option<i64> {
    let text = raw.trim();
    let (time, fraction) = match text.split_once('.') {
        Some((s, ms)) if (1..=3).contains(&ms.len()) && ms.bytes().all(|c| c.is_ascii_digit()) => {
            (s, ms.parse::<i64>().ok()? * 10i64.pow(3 - ms.len() as u32))
        }
        Some(_) => return None,
        None => (text, 0),
    };
    let mut seconds = 0i64;
    for (index, part) in time.split(':').enumerate() {
        if index > 2 || part.is_empty() || !part.bytes().all(|c| c.is_ascii_digit()) {
            return None;
        }
        let component = part.parse::<i64>().ok()?;
        if index > 0 && component >= 60 {
            return None;
        }
        seconds = seconds.checked_mul(60)?.checked_add(component)?;
    }
    seconds.checked_mul(1000)?.checked_add(fraction)
}

pub(crate) fn matches(n: usize, name: &str, query: &str) -> bool {
    let query = query.trim();
    if query.is_empty() {
        return true;
    }
    query
        .split([',', '，', ' '])
        .filter(|v| !v.is_empty())
        .any(|q| {
            if let Ok(i) = q.parse::<usize>() {
                return i == n;
            }
            if let Some((a, b)) = q.split_once('-')
                && let (Ok(start), Ok(end)) = (a.parse::<usize>(), b.parse::<usize>())
            {
                return (start..=end).contains(&n);
            }
            name.to_lowercase().contains(&q.to_lowercase())
        })
}

pub(crate) fn chapters(layout: &Layout) -> Vec<(String, i64, i64)> {
    let duration = layout.duration_ms;
    let mut tracks = vec![];
    for chapter in &layout.chapters {
        if chapter.start_ms >= 0
            && chapter.end_ms > chapter.start_ms
            && chapter.end_ms <= duration
            && tracks
                .last()
                .is_none_or(|(_, _, end)| *end <= chapter.start_ms)
        {
            let title = if chapter.title.trim().is_empty() {
                format!("第 {} 章", tracks.len() + 1)
            } else {
                chapter.title.clone()
            };
            tracks.push((title, chapter.start_ms, chapter.end_ms));
        }
    }
    if tracks.is_empty() {
        tracks = layout
            .tracks
            .iter()
            .enumerate()
            .map(|(i, t)| {
                let label = t
                    .label
                    .as_deref()
                    .filter(|s| !s.trim().is_empty())
                    .map(str::to_owned)
                    .unwrap_or_else(|| format!("第 {} 集", i + 1));
                (label, t.offset_ms, t.offset_ms + t.duration_ms)
            })
            .collect();
    }
    tracks
}
pub(crate) fn detail(album: Album, allowed: bool) -> (Detail, Option<Edition>) {
    fn names(people: &[Person]) -> String {
        people
            .iter()
            .map(|p| match p.volume.filter(|n| (1..=1_000_000).contains(n)) {
                Some(n) => format!("{}  ·  第 {n} 卷", p.name),
                None => p.name.clone(),
            })
            .collect::<Vec<_>>()
            .join("、")
    }
    let credits = [
        ("作者", album.authors),
        ("演播", album.narrators),
        ("系列", album.series),
    ]
    .into_iter()
    .filter(|(_, people)| !people.is_empty())
    .map(|(label, people)| format!("{label}  {}", names(&people)))
    .collect::<Vec<_>>()
    .join("\n");
    let mut tracks = Vec::new();
    let duration = album.duration_ms.unwrap_or_default();
    let mut reason = if !allowed {
        "站点未开放同源播放"
    } else if !album.permissions.play {
        "暂无播放权限"
    } else if album.availability != "available" {
        "音频暂不可用"
    } else {
        ""
    };
    let mut edition = None;
    if let Some(layout) = album.timeline.filter(|layout| timeline(layout).is_ok()) {
        tracks = chapters(&layout);
        if reason.is_empty() {
            edition = Some(Edition {
                item: album.item_id,
                layout,
            });
        }
    } else if reason.is_empty() {
        reason = "暂无有效音轨";
    }
    (
        Detail {
            target: -1,
            key: edition
                .as_ref()
                .map(|e| format!("{}/{}", e.item, e.layout.media_version_id))
                .unwrap_or_default(),
            title: album.title,
            credits,
            description: plain(album.description.as_deref().unwrap_or_default()),
            tracks,
            duration,
            unavailable: reason,
        },
        edition,
    )
}

// Re-encode an authenticated thumbnail with strict pixel and allocation limits.
// This also makes WebP/JPEG consistent across both platform image APIs.
pub(crate) fn png(bytes: Vec<u8>, size: u32) -> Result<Vec<u8>> {
    const ERR: &str = "无法读取封面";
    let mut input = image::ImageReader::new(Cursor::new(bytes))
        .with_guessed_format()
        .map_err(|_| ERR)?;
    let mut limits = image::Limits::default();
    limits.max_image_width = Some(2048);
    limits.max_image_height = Some(2048);
    limits.max_alloc = Some(32 * 1024 * 1024);
    input.limits(limits);
    let image = input.decode().map_err(|_| ERR)?;
    let small = if image.width() > size || image.height() > size {
        image.thumbnail(size, size)
    } else {
        image
    };
    let mut out = Cursor::new(Vec::new());
    small
        .write_to(&mut out, image::ImageFormat::Png)
        .map_err(|_| ERR)?;
    Ok(out.into_inner())
}

pub(crate) fn fraction(position: u64, duration: u64) -> Option<i32> {
    (duration > 0)
        .then(|| ((u128::from(position.min(duration)) * 10_000) / u128::from(duration)) as i32)
}

/// Sample only the sanitized, bounded PNG. Favor saturated midtones over
/// paper, dark borders and transparent areas when tinting the native player.
pub(crate) fn appearance(bytes: &[u8]) -> Option<(u32, Vec<u8>)> {
    let mut reader = image::ImageReader::with_format(Cursor::new(bytes), image::ImageFormat::Png);
    let mut limits = image::Limits::default();
    limits.max_image_width = Some(480);
    limits.max_image_height = Some(480);
    limits.max_alloc = Some(8 * 1024 * 1024);
    reader.limits(limits);
    let frame = reader.decode().ok()?.to_rgba8();
    let mut bins = [[0u64; 4]; 512];
    for y in (0..frame.height()).step_by(6) {
        for x in (0..frame.width()).step_by(6) {
            let [r, g, b, a] = frame.get_pixel(x, y).0.map(u64::from);
            let hi = r.max(g).max(b);
            let lo = r.min(g).min(b);
            if a < 160 || hi < 48 || lo > 217 || hi - lo < 20 {
                continue;
            }
            let i = ((r >> 5) * 64 + (g >> 5) * 8 + (b >> 5)) as usize;
            let weight = hi - lo + 24;
            for (sum, value) in bins[i].iter_mut().zip([1, r, g, b]) {
                *sum += value * weight;
            }
        }
    }
    let [n, r, g, b] = bins.into_iter().max_by_key(|v| v[0])?;
    let color = if n > 0 {
        [r, g, b].map(|v| (v / n) as u8)
    } else {
        [0x22, 0x8d, 0x93]
    };
    let tint = u32::from_be_bytes([0, color[0], color[1], color[2]]);
    Some((tint, backdrop(&frame, color)?))
}

/// Diffuse a tiny thumbnail for the listening room. Keep text areas dark
/// even on a white cover. Nothing here is cached or sent over the network.
fn backdrop(frame: &image::RgbaImage, color: [u8; 3]) -> Option<Vec<u8>> {
    use image::imageops;
    let (width, height) = (64, 42);
    let miniature = imageops::thumbnail(frame, width, height);
    let diffuse = imageops::blur(&miniature, 6.2);
    let field = image::RgbImage::from_fn(width, height, |x, y| {
        let [r, g, b, a] = diffuse.get_pixel(x, y).0;
        let sample = [r, g, b].map(f32::from);
        let luma = sample[0] * 0.25 + sample[1] * 0.65 + sample[2] * 0.10;
        let contrast = (105.0 / luma.max(1.0)).min(1.0) * f32::from(a) / 255.0;
        let u = x as f32 / width as f32;
        let v = y as f32 / height as f32;
        let glow = (1.0 - (u - 0.26).powi(2) * 1.3 - (v - 0.35).powi(2) * 1.9).max(0.0);
        let depth = 1.0 - (v * v * 0.61);
        image::Rgb(std::array::from_fn(|i| {
            let channel = (sample[i] * 1.35 - luma * 0.35).max(0.0);
            let base = [10.0, 17.0, 25.0][i];
            let wash = f32::from(color[i]) * (0.085 + 0.18 * glow);
            (base + (channel * contrast * 0.38 + wash) * depth) as u8
        }))
    });
    let mut out = Cursor::new(Vec::new());
    field.write_to(&mut out, image::ImageFormat::Png).ok()?;
    Some(out.into_inner())
}

#[cfg(test)]
mod tests {
    use super::*;
    use audnext_site::media::{Chapter, Track};

    #[test]
    fn cover_appearance_is_bounded_and_handles_plain_or_malformed_covers() {
        for (rgba, tint) in [
            ([255, 255, 255, 255], 0x228d93),
            ([8, 120, 107, 255], 0x08786b),
            ([230, 55, 90, 0], 0x228d93),
        ] {
            let mut data = Cursor::new(Vec::new());
            image::RgbaImage::from_pixel(11, 9, image::Rgba(rgba))
                .write_to(&mut data, image::ImageFormat::Png)
                .unwrap();
            let (actual, field) = appearance(data.get_ref()).unwrap();
            assert_eq!(actual, tint);
            let pixels = image::load_from_memory(&field).unwrap().to_rgb8();
            assert_eq!(pixels.dimensions(), (64, 42));
            assert!(
                pixels
                    .pixels()
                    .all(|p| p[0] < 120 && p[1] < 120 && p[2] < 120)
            );
        }
        assert!(appearance(&[0; 32]).is_none());
    }

    fn book() -> Album {
        let version = Uuid::from_u128(1);
        Album {
            favorite: None,
            library_id: None,
            item_id: Uuid::from_u128(2),
            title: "示例".into(),
            authors: vec![],
            narrators: vec![],
            series: vec![],
            cover: None,
            description: Some("<p>文字 &amp; <b>重点</b></p><br>第 2 行".into()),
            permissions: audnext_site::Permissions {
                play: true,
                download: false,
            },
            availability: "available".into(),
            duration_ms: Some(1000),
            media_version_id: Some(version),
            timeline: Some(Layout {
                media_version_id: version,
                duration_ms: 1000,
                tracks: vec![Track {
                    track_id: Uuid::from_u128(3),
                    offset_ms: 0,
                    duration_ms: 1000,
                    label: Some("第一集".into()),
                }],
                chapters: vec![],
            }),
        }
    }

    #[test]
    fn chapter_fallback_and_plain_summary() {
        let (d, play) = detail(book(), true);
        assert_eq!(d.description, "文字 & 重点\n第 2 行");
        assert_eq!(d.tracks, vec![("第一集".into(), 0, 1000)]);
        assert!(play.is_some());
        let mut a = book();
        a.timeline.as_mut().unwrap().chapters = vec![Chapter {
            title: "章节".into(),
            start_ms: 20,
            end_ms: 500,
        }];
        assert_eq!(detail(a, true).0.tracks[0].1, 20);
    }

    #[test]
    fn unavailable_or_unauthorized_albums_cannot_start_a_session() {
        assert!(detail(book(), false).1.is_none());
        let mut a = book();
        a.permissions.play = false;
        assert!(detail(a, true).1.is_none());
        let mut a = book();
        a.availability = "processing".into();
        assert!(detail(a, true).1.is_none());
        let mut a = book();
        a.timeline.as_mut().unwrap().tracks[0].offset_ms = -1;
        assert!(detail(a, true).1.is_none());
        assert!(png(b"not a thumbnail".to_vec(), 120).is_err());
    }
}
