#ifndef AUDNEXT_H
#define AUDNEXT_H
#include <stdint.h>
#ifdef __cplusplus
extern "C" {
#endif

// All calls for one handle must be serialized on a background queue.
// Builds a synthetic in-memory shelf. No server, real library, or disk writes.
typedef struct AudShelf AudShelf;
typedef struct AudPage AudPage;
AudShelf *aud_shelf_demo(uint32_t books);
void aud_shelf_free(AudShelf *shelf);
// UTF-8 query, empty for all books. Offset is zero-based. Limit 1..200.
// A null handle or page means failure. Page owns all its strings.
AudPage *aud_search(AudShelf *shelf, const char *query, uint32_t offset, uint32_t limit);
uint32_t aud_page_len(const AudPage *page);
uint32_t aud_page_id(const AudPage *page, uint32_t index);
const char *aud_page_title(const AudPage *page, uint32_t index);
const char *aud_page_author(const AudPage *page, uint32_t index);
void aud_page_free(AudPage *page);

#ifdef __cplusplus
}
#endif
#endif
