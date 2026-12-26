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

// Online API. Serialize ALL calls for a reader on a background queue.
// Return 1 for success, 0 for failure. Pass UTF-8 strings without embedded NULs.
// The reader owns the error text until its next operation. A page owns its text
// independently of the reader. Never put credentials into logs or command lines.
typedef struct AudReader AudReader;
AudReader *aud_reader_new(void);
int32_t aud_reader_login(AudReader *reader, const char *site, const char *user, const char *password);
int32_t aud_reader_active(const AudReader *reader);
const char *aud_reader_error(const AudReader *reader);
#define AUD_SHELF 0u
#define AUD_LISTENING 1u
#define AUD_CATALOG 2u
// Zero-based page index. Search only in the catalog. Page 0 resets cursor history.
AudPage *aud_reader_page(AudReader *reader, uint32_t section, const char *query, uint32_t index);
int32_t aud_page_has_next(const AudPage *page);
// Online rows use a UUID and display metadata in aud_page_author. Demo rows use aud_page_id.
const char *aud_page_item_id(const AudPage *page, uint32_t index);
int32_t aud_page_favorite(const AudPage *page, uint32_t index); // -1 unknown, 0 no, 1 yes
int32_t aud_reader_favorite(AudReader *reader, const char *item_id, int32_t value);
int32_t aud_reader_logout(AudReader *reader); // always clears local state
void aud_reader_free(AudReader *reader); // best-effort sign out if still connected

#ifdef __cplusplus
}
#endif
#endif
