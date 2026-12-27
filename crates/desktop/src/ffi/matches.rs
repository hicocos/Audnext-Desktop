//! Emphasize literal matches without changing the site's order or editing the
//! displayed string. AppKit and WinUI both count text positions in UTF-16.
use super::Page;

#[derive(Clone, Copy, Default, Debug, PartialEq, Eq)]
#[repr(C)]
pub(super) struct TextMatch {
    start: u32,
    length: u32,
}

pub(super) struct Terms(Vec<Vec<char>>);

fn fold(ch: char) -> impl Iterator<Item = char> {
    let ch = match ch {
        '！'..='～' => char::from_u32(ch as u32 - 0xfee0).unwrap_or(ch),
        _ => ch,
    };
    ch.to_lowercase()
}

impl Terms {
    pub(super) fn new(query: &str) -> Self {
        if query.contains("://") || query.len() > 512 {
            return Self(Vec::new());
        }
        Self(
            query
                .split_whitespace()
                .take(12)
                .map(|word| word.chars().flat_map(fold).collect())
                .collect(),
        )
    }

    pub(super) fn find(&self, text: &str) -> Vec<TextMatch> {
        let mut hits: Vec<TextMatch> = Vec::new();
        if self.0.is_empty() || text.is_empty() {
            return hits;
        }
        // Bound extra work even when the server supplies a very long credit.
        // The visible portion of a single-line label is considerably shorter.
        let mut normalized = Vec::new();
        let mut units = Vec::new();
        let mut position = 0;
        for ch in text.chars().take(2048) {
            let end = position + ch.len_utf16() as u32;
            for mapped in fold(ch) {
                normalized.push(mapped);
                units.push((position, end));
            }
            position = end;
        }
        for (i, &(start, _)) in units.iter().enumerate() {
            let Some(width) = self
                .0
                .iter()
                .filter(|w| normalized[i..].starts_with(w))
                .map(Vec::len)
                .max()
            else {
                continue;
            };
            let end = units[i + width - 1].1;
            if let Some(last) = hits.last_mut()
                && start <= last.start + last.length
            {
                last.length = last.length.max(end - last.start);
                continue;
            }
            if hits.len() == 16 {
                break;
            }
            hits.push(TextMatch {
                start,
                length: end - start,
            });
        }
        hits
    }
}

#[unsafe(no_mangle)]
extern "C" fn aud_page_match(page: Option<&Page>, row: u32, field: u32, index: u32) -> TextMatch {
    page.and_then(|p| p.0.get(row as usize))
        .and_then(|item| item.matches.get(field as usize))
        .and_then(|marks| marks.get(index as usize))
        .copied()
        .unwrap_or_default()
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn matches_are_bounded_and_use_original_utf16_positions() {
        let marks = Terms::new("森 森林 林舟 mix  🎧").find("𠮷 · 森林舟，Ｍix🎧");
        assert_eq!(
            marks,
            [
                TextMatch {
                    start: 5,
                    length: 3
                },
                TextMatch {
                    start: 9,
                    length: 5
                }
            ]
        );
        assert_eq!(Terms::new("a").find(&"A ".repeat(200)).len(), 16);
        assert!(Terms::new("https://books.example").find("books").is_empty());
        assert!(Terms::new("   ").find("  ").is_empty());
        assert_eq!(
            Terms::new("İ").find("aİ"),
            [TextMatch {
                start: 1,
                length: 1
            }]
        );
        assert_eq!(aud_page_match(None, 0, 0, 0), TextMatch::default());
    }
}
