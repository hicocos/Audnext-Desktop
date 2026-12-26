//! Short-lived first pages and resized artwork belong to one login only.
use super::*;
use std::{collections::VecDeque, time::Instant};
type ArtKey = (Uuid, Uuid);
struct First {
    when: Instant,
    section: Section,
    options: u32,
    books: Books,
}
#[derive(Default)]
pub(super) struct Browse {
    first: Vec<First>,
    pub options: u32,
    covers: VecDeque<(ArtKey, Vec<u8>)>,
}
impl Browse {
    pub fn clear_pages(&mut self) {
        self.first.clear()
    }
    fn get(&self, section: Section, options: u32) -> Option<Books> {
        self.first
            .iter()
            .find(|p| {
                p.section == section
                    && p.options == options
                    && p.when.elapsed() < Duration::from_secs(30)
            })
            .map(|p| p.books.clone())
    }
    fn set(&mut self, section: Section, options: u32, books: &Books) {
        self.first.retain(|p| p.section != section);
        self.first.push(First {
            when: Instant::now(),
            section,
            options,
            books: books.clone(),
        })
    }
    pub fn art(&mut self, c: &Cover) -> Option<Vec<u8>> {
        let index = self
            .covers
            .iter()
            .position(|(k, _)| *k == (c.media_version_id, c.resource_id))?;
        let value = self.covers.remove(index)?;
        let image = value.1.clone();
        self.covers.push_front(value);
        Some(image)
    }
    pub fn cache(&mut self, c: &Cover, image: &[u8]) {
        if image.len() > 180_000 {
            return;
        }
        self.covers
            .push_front(((c.media_version_id, c.resource_id), image.to_vec()));
        self.covers.truncate(120);
    }
}
impl Reader {
    pub(super) fn fetch(
        &mut self,
        section: Section,
        query: &str,
        index: usize,
        options: u32,
    ) -> Result<Books> {
        let filter = if section == Section::Catalog {
            options & 7
        } else {
            0
        };
        let fresh = options & 8 != 0;
        if index > 0 && self.browse.options != filter {
            return Err(INVALID_PAGE);
        }
        self.browse.options = filter;
        let reusable = query.is_empty() && index == 0;
        if reusable
            && !fresh
            && let Some(page) = self.browse.get(section, filter)
        {
            return Ok(page);
        }
        let cursor = self.pages.cursor(section, query, index)?.map(str::to_owned);
        let result = if section == Section::Home {
            let cached = (!fresh)
                .then(|| self.browse.get(Section::Listening, 0))
                .flatten();
            let (home, continue_page) = self.online(async |s| {
                // Early installations without the public site description only
                // expose the original reader endpoints.
                if s.rules().name.is_none() {
                    return Ok((s.books(Section::Shelf, "", None, PAGE_SIZE).await?, None));
                }
                let recent = if let Some(page) = cached {
                    page
                } else {
                    s.books(Section::Listening, "", None, PAGE_SIZE).await?
                };
                let data = match s.home(&recent).await {
                    Ok(v) => v,
                    Err(audnext_site::sync::MISSING) => {
                        s.books(Section::Shelf, "", None, PAGE_SIZE).await?
                    }
                    Err(e) => return Err(e),
                };
                Ok((data, Some(recent)))
            })?;
            if let Some(recent) = continue_page {
                self.browse.set(Section::Listening, 0, &recent);
            }
            Ok(home)
        } else {
            self.online(async |s| {
                s.filtered(section, query, cursor.as_deref(), PAGE_SIZE, filter)
                    .await
            })
        };
        if let Ok(books) = &result
            && reusable
        {
            self.browse.set(section, filter, books)
        }
        if result.is_err() {
            self.browse.clear_pages()
        }
        result
    }
}
