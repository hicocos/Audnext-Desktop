//! Plain text only. No external assets, markup renderer, file paths or network.
use super::{Cue, MAX_BYTES};
use crate::album::milliseconds;
use audnext_site::Result;
use std::collections::HashSet;

const OVERSIZE: &str = "字幕过长，请分轨导入（最多 5 万句）";
const MISSING: &str = "没有识别到时间轴，请选择 SRT、WebVTT 或 LRC 字幕";
const ENCODING: &str = "字幕编码无法读取，请转为 UTF-8 后重试";
const MAX_LINES: usize = 50000;
const MAX_TEXT: usize = 2048;

fn decode(bytes: &[u8]) -> Result<String> {
    if bytes.is_empty() || bytes.len() > MAX_BYTES {
        return Err("请选择不超过 4 MB 的字幕文件");
    }
    let encoding = if bytes.starts_with(&[255, 254]) {
        encoding_rs::UTF_16LE
    } else if bytes.starts_with(&[254, 255]) {
        encoding_rs::UTF_16BE
    } else if let Ok(text) = std::str::from_utf8(bytes) {
        return Ok(text.trim_start_matches('\u{feff}').into());
    } else {
        encoding_rs::GB18030
    };
    encoding
        .decode_without_bom_handling_and_without_replacement(bytes)
        .map(|s| s.trim_start_matches('\u{feff}').into())
        .ok_or(ENCODING)
}

fn stamp(raw: &str) -> Option<i64> {
    let raw = raw.trim();
    if raw.len() > 20 || !raw.contains(':') {
        return None;
    }
    let tail = raw.rsplit(':').next()?.split(['.', ',']).next()?;
    if tail.len() > 2 {
        return None;
    }
    milliseconds(&raw.replace(',', "."))
}

fn clean(value: &str) -> String {
    let mut plain = String::new();
    let mut remaining = value;
    while !remaining.is_empty() && plain.len() < MAX_TEXT * 4 {
        let c = remaining.chars().next().unwrap();
        remaining = &remaining[c.len_utf8()..];
        if c == '<' || (c == '{' && remaining.starts_with('\\')) {
            let stop = if c == '<' { '>' } else { '}' };
            if let Some(n) = remaining
                .as_bytes()
                .iter()
                .take(200)
                .position(|&b| b == stop as u8)
            {
                let tag = remaining[..n]
                    .trim_start_matches('/')
                    .split([' ', '.', '/'])
                    .next()
                    .unwrap_or("")
                    .to_ascii_lowercase();
                if c == '{'
                    || tag.starts_with(|v: char| v.is_ascii_digit())
                    || matches!(
                        tag.as_str(),
                        "i" | "u" | "b" | "c" | "v" | "ruby" | "rt" | "font" | "lang" | "br"
                    )
                {
                    if tag == "br" {
                        plain.push('\n');
                    }
                    remaining = &remaining[n + 1..];
                    continue;
                }
            }
        }
        if !c.is_control() || c == '\n' || c == '\t' {
            plain.push(c);
        }
    }
    html_escape::decode_html_entities(&plain)
        .trim()
        .chars()
        .filter(|c| *c != '\0')
        .take(MAX_TEXT)
        .collect()
}

fn timed(lines: &[&str]) -> Result<Vec<Cue>> {
    let mut result = Vec::new();
    let mut i = 0;
    while let Some(raw) = lines.get(i) {
        i += 1;
        let raw = raw.trim();
        if matches!(raw, "NOTE" | "STYLE" | "REGION") || raw.starts_with("NOTE ") {
            while i < lines.len() && !lines[i].trim().is_empty() {
                i += 1;
            }
            continue;
        }
        let Some((a, b)) = raw.split_once("-->") else {
            continue;
        };
        let (Some(start), Some(end)) = (stamp(a), b.split_whitespace().next().and_then(stamp))
        else {
            continue;
        };
        let mut content = String::new();
        while let Some(line) = lines.get(i) {
            if line.trim().is_empty() || line.contains("-->") {
                break;
            }
            if content.len() < MAX_TEXT * 4 {
                content.push_str(line);
                content.push('\n');
            }
            i += 1;
        }
        let text = clean(&content);
        if end > start && !text.is_empty() {
            result.push(Cue { start, end, text });
        }
        if result.len() > MAX_LINES {
            return Err(OVERSIZE);
        }
    }
    Ok(result)
}

fn offset(row: &str) -> Option<i64> {
    let tag = row.trim().strip_prefix('[')?.strip_suffix(']')?;
    let (key, v) = tag.split_once(':')?;
    if !key.eq_ignore_ascii_case("offset") || v.trim().len() > 9 {
        return None;
    }
    v.trim().parse().ok()
}
fn lyrics(lines: &[&str]) -> Result<Vec<Cue>> {
    let adjustment = lines.iter().find_map(|row| offset(row)).unwrap_or(0);
    let mut result = Vec::new();
    let mut total = 0;
    for raw in lines {
        let mut times = vec![];
        let mut rest = raw.trim_start();
        while let Some((code, next)) = rest.strip_prefix('[').and_then(|s| s.split_once(']')) {
            if code.len() > 20 {
                break;
            }
            let mut code = code.to_string();
            if code.matches(':').count() == 2
                && let Some(p) = code.rfind(':')
            {
                code.replace_range(p..=p, ".");
            }
            let Some(time) = stamp(&code) else { break };
            times.push((time - adjustment).max(0));
            rest = next.trim_start();
            if times.len() > 100 {
                return Err(OVERSIZE);
            }
        }
        if times.is_empty() {
            continue;
        }
        let text = clean(rest);
        if text.is_empty() {
            continue;
        }
        total += times.len() * text.len();
        if result.len() + times.len() > MAX_LINES || total > MAX_BYTES * 2 {
            return Err(OVERSIZE);
        }
        for start in times {
            result.push(Cue {
                start,
                end: i64::MAX,
                text: text.clone(),
            });
        }
    }
    Ok(result)
}

pub fn parse(bytes: &[u8], origin: i64, limit: i64) -> Result<Vec<Cue>> {
    if origin < 0 || limit <= origin {
        return Err(MISSING);
    }
    let text = decode(bytes)?.replace("\r\n", "\n").replace('\r', "\n");
    if text.bytes().filter(|v| *v == b'\n').take(500001).count() > 500000 {
        return Err(OVERSIZE);
    }
    let lines = text.lines().collect::<Vec<_>>();
    let mut source = if text.contains("-->") {
        timed(&lines)?
    } else {
        lyrics(&lines)?
    };
    if source.is_empty() {
        return Err(MISSING);
    }
    source.retain(|v| v.start < limit - origin);
    if source.is_empty() {
        return Err("字幕时间超出了音频范围，请确认使用整书还是当前音轨");
    }
    source.sort_by_key(|v| v.start);
    let mut result: Vec<Cue> = Vec::new();
    for group in source.chunk_by(|a, b| a.start == b.start) {
        let start = origin + group[0].start;
        if let Some(last) = result.last_mut() {
            last.end = last.end.min(start);
        }
        let end = origin
            + group
                .iter()
                .map(|v| v.end)
                .max()
                .unwrap()
                .min(limit - origin);
        let text = if group.len() == 1 {
            group[0].text.clone()
        } else {
            let mut seen = HashSet::new();
            group
                .iter()
                .map(|v| v.text.as_str())
                .filter(|t| seen.insert(*t))
                .collect::<Vec<_>>()
                .join("\n")
                .chars()
                .take(MAX_TEXT)
                .collect()
        };
        result.push(Cue { start, end, text });
    }
    Ok(result)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn utf16_webvtt_merges_duplicate_timestamps_skips_style_and_clips_overlaps() {
        let raw = "\u{feff}WEBVTT\r\n\r\nSTYLE\r\n::cue { color: red; }\r\n\r\n\
            00:00.500 --> 00:03.000 align:start\r\n<i>晨光</i>\r\n\r\n\
            00:00,500 --> 00:02,900\r\n晨光\r\n\r\n\
            00:00.500 --> 00:02.800\r\n潮声\r\n\r\n\
            00:02.750 --> 00:20.100\r\n山谷 &amp; 河流";
        let bytes: Vec<_> = raw.encode_utf16().flat_map(u16::to_le_bytes).collect();
        let cues = parse(&bytes, 5000, 10000).unwrap();
        assert_eq!(cues.len(), 2);
        assert_eq!(cues[0].text, "晨光\n潮声");
        assert_eq!((cues[0].start, cues[0].end), (5500, 7750));
        assert_eq!(cues[1].text, "山谷 & 河流");
        assert_eq!(cues[1].end, 10000);
    }
    #[test]
    fn invalid_or_excessive_captions_are_rejected() {
        assert!(parse(&vec![0; MAX_BYTES + 1], 0, 20000).is_err());
        assert!(parse(b"12:04:00 --> 12:03:00\nX\n", 0, 10000).is_err());
        assert!(parse(b"[00:30.00]Outside", 500, 2000).is_err());
        assert!(parse(b"[00:72.54]Bad time", 0, 999999).is_err());
    }
}
