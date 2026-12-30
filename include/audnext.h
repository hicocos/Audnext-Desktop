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
// Optional compact credit for the cover wall. Null keeps aud_page_author.
const char *aud_page_byline(const AudPage *page, uint32_t index);
// UTF-16 offsets into title (field 0), subtitle (1) or compact credit (2).
// Read marks from index 0 until length is 0. No markup is parsed or returned.
typedef struct AudTextMatch { uint32_t start, length; } AudTextMatch;
AudTextMatch aud_page_match(const AudPage *page, uint32_t row, uint32_t field, uint32_t index);
// For people only. Request the authenticated portrait via the thumbnail queue.
int32_t aud_page_portrait(const AudPage *page, uint32_t index);
void aud_page_free(AudPage *page);

// Nonblocking process-wide release worker. No reader handle, account or site.
// Start once. Use the displayed snapshot revision for each user command.
// Stale clicks are ignored. Cancel interrupts a pending download immediately.
#define AUD_UPDATE_START 0u
#define AUD_UPDATE_CHECK 1u
#define AUD_UPDATE_ENABLE 2u
#define AUD_UPDATE_DISABLE 3u
#define AUD_UPDATE_SNOOZE 4u
#define AUD_UPDATE_DOWNLOAD 5u
#define AUD_UPDATE_CANCEL 6u
#define AUD_UPDATE_OPEN 7u
#define AUD_UPDATE_SWITCH 8u
int32_t aud_update_command(uint32_t operation, uint64_t revision);
// One UI consumer. Owned UTF-8 JSON, null if unchanged. A nonempty file
// is delivered only once in response to an explicit, reverified OPEN.
// Keep the snapshot until the system shell opens the file, then free it
// before polling again. On Windows this also releases its read-only lock.
char *aud_update_snapshot(uint64_t previous);
void aud_update_snapshot_free(char *data);

// Local UI preferences, independent of reader handles and cloud preferences.
// Zero means Liquid Glass with normal transparency and motion.
#define AUD_MATERIAL_CLASSIC 1u
#define AUD_MATERIAL_OPAQUE 2u
#define AUD_MATERIAL_STILL 4u
uint32_t aud_material_flags(void);
// Local to this computer, available before sign-in. Explicit Quit always exits.
int32_t aud_background_enabled(void);
int32_t aud_material_set(uint32_t mask, uint32_t value); // change masked bits, 1 on success

// Online API. Serialize ALL calls for a reader on a background queue.
// Return 1 for success, 0 for failure. Pass UTF-8 strings without embedded NULs.
// The reader owns the error text until its next operation. A page owns its text
// independently of the reader. Never put credentials into logs or command lines.
typedef struct AudReader AudReader;
AudReader *aud_reader_new(void);
// Native adapters publish local Wi-Fi/Ethernet IPs on network changes. A
// generation is valid for HTTP only after the user approves that site.
void aud_network_changed(const char *addresses);
// Thread-safe, independent of LAN consent. 0 unknown, 1 unmetered,
// 2 metered or low-data mode, 3 disconnected. No network identifiers.
void aud_network_cost(int32_t cost);
uint64_t aud_network_generation(void);
int32_t aud_reader_connect(AudReader *reader, const char *site, const char *user, const char *password,
                           int32_t remember, int32_t recent, uint64_t approved_network);
// Interactive login returns 0 on failure, 1 on success, 2 for a Telegram
// code, 3 for a fresh Geetest widget. Copy the prompt before the next call.
// Submit exactly one response for that step or cancel and clear the attempt.
int32_t aud_reader_begin_login(AudReader *reader, const char *site, const char *user, const char *password,
    int32_t remember, int32_t recent, uint64_t approved_network);
const char *aud_reader_login_prompt(const AudReader *reader);
int32_t aud_reader_verify_login(AudReader *reader,int32_t step,const char *answer);
void aud_reader_cancel_login(AudReader *reader);
// Borrowed JSON. Copy before the next panel call or freeing the reader.
// Modal variant returns the previous page title and scroll offset in addition
// to the panel. Start with offset=-1. Use "panel.back" to reload a parent.
// Background badge and preview reads should still use aud_reader_panel.
const char *aud_reader_visit_panel(AudReader *reader, const char *action, const char *key,
                                   const char *value, int64_t arg, int64_t offset);
// Count trimmed UTF-8 scalars for the editor. name=1 rejects control
// characters in a list name. Returns -1 on invalid input. No reader required.
int32_t aud_reading_length(const char *value, uint32_t name);
const char *aud_reader_panel(AudReader *reader, const char *action, const char *key, const char *value, int64_t arg);

int32_t aud_reader_login(AudReader *reader, const char *site, const char *user, const char *password);
// remember=1 enables protected automatic login. No secret crosses the ABI on restore.
int32_t aud_reader_sign_in(AudReader *reader, const char *site, const char *user, const char *password, int32_t remember);
// Borrowed origin on success, empty when disabled, NULL on failure. Copy before next call.
const char *aud_reader_restore(AudReader *reader);
int32_t aud_reader_forget(AudReader *reader); // remove saved login while signed out
int32_t aud_reader_active(const AudReader *reader);
// Call on the reader queue, including when minimized. The core samples audio
// output and throttles background requests. No login or playback is started.
#define AUD_PLATFORM_WINDOWS 1
#define AUD_PLATFORM_MACOS 2
void aud_reader_presence(AudReader *reader, int32_t platform, int32_t visible);
const char *aud_reader_error(const AudReader *reader);
#define AUD_SHELF 0u
#define AUD_LISTENING 1u
#define AUD_CATALOG 2u
#define AUD_DOWNLOADS 3u
#define AUD_HOME 4u
// Reopen the last non-signed-out profile without sending any network requests.
int32_t aud_reader_offline(AudReader *reader);
typedef struct AudDownload {
    int32_t state;  // -1 error, 0 absent, 1 queued, 2 downloading, 3 paused, 4 ready, 5 failed, 6 denied, 7 expired
    int32_t allowed;
    int64_t bytes;
    int64_t total;
    uint32_t done;
    uint32_t count;
    int64_t until;
    int32_t local;
    uint32_t pending;
} AudDownload;
// With no album selected, count/done are all/ready albums, bytes is saved audio,
// and pending includes both queued and running albums.
AudDownload aud_reader_download_state(AudReader *reader);
const char *aud_reader_download_text(const AudReader *reader); // copy before next poll
// Compact source and licence/rate strings (0 and 1), borrowed until the
// next download poll. Both empty for an overview, null on invalid index.
const char *aud_reader_download_line(const AudReader *reader, uint32_t index);
// 1 enqueue/resume, 2 pause, 3 remove from this device, 4 use the downloaded
// version of the current online album, 5 use its online source instead.
// 6 checks the existing edition's licence without requeueing audio.
// 5 is available only when the current detail was authorized online.
int32_t aud_reader_can_stream(const AudReader *reader);
int32_t aud_reader_download(AudReader *reader, int32_t action);
// Zero-based page index. Search in catalog or downloads. Page 0 starts a new cursor trail.
// 4 = home. Options: bits 0-1 all / not started / in progress / completed,
// 4 title order, 8 bypass first-page cache, 16 newest first (when supported).
// 32 use saved order, 64 save explicit order on catalog page zero (0 relevance).
// For other callers omitting both flags preserves explicit ordering.
// 256 authors or 512 narrators instead of books. 1024 records an intentional
// search submission in the local history when the owner has enabled it.
// AUD_RETURN_PAGE asks to restore an prior shelf, directory or active contributor cursor on
// Back. A changed sort, missing trail or invalid anchor restarts at page 0.
#define AUD_RETURN_PAGE 2048u
// Catalog only, empty query. Standard book rows, scope, cursor and selection
// semantics. Discovery has its own layout, independent of search and catalog.
#define AUD_DISCOVER_MIX 4096u
#define AUD_DISCOVER_NEW 8192u
// Downloads only: low 3 bits = all, ready, tasks, issues, expires in 3 days,
// resumable, unstarted, played to the end. The last three use local positions.
// On page zero, 64 saves (options >> 4) & 3 as the local order returned by
// aud_page_order: 0 newest, 1 largest, 2 earliest expiry, 3 natural title.
// Pass 64 | 128 to save order 4 (recently played).
AudPage *aud_reader_browse(AudReader *reader, uint32_t section, const char *query, uint32_t index, uint32_t options);
// Open or refine one visible contributor's books. Mode must be 256 for
// authors or 512 for narrators. Pass the same UUID on subsequent pages,
// including after returning from an album. Options use the book filters.
AudPage *aud_reader_works(AudReader *reader, uint32_t mode, const char *person, const char *query, uint32_t index, uint32_t options);
AudPage *aud_reader_page(AudReader *reader, uint32_t section, const char *query, uint32_t index);
// One-shot cancellation for a page GET. Keep this token alive through both
// calls. Only cancel may run on another thread, without accessing the reader.
// Free after the query and any cancellation have returned. Refresh operations
// are never interrupted. A cancelled request returns NULL, like other errors.
typedef struct AudPageRequest AudPageRequest;
AudPageRequest *aud_page_request_new(void);
void aud_page_request_cancel(const AudPageRequest *request);
void aud_page_request_free(AudPageRequest *request);
// For ordinary browsing pass mode=0 and person=NULL. For a contributor use
// AUD_CATALOG and the same mode and UUID as aud_reader_works. The token can
// be NULL for synchronous readers that do not need cancellation.
AudPage *aud_reader_query(AudReader *reader, uint32_t section, const char *query, uint32_t index, uint32_t options,
                          uint32_t mode, const char *person, const AudPageRequest *request);
// Snapshot metadata remains valid until this page is freed.
const char *aud_page_library(const AudPage *page);
const char *aud_page_counts(const AudPage *page);
// On the reader queue only. 0 idle, 1 waiting for a home section, 2 ready.
// At 2 reload home page zero without the refresh bit to merge the result.
int32_t aud_reader_home_status(const AudReader *reader);
// Query directly after the home merge, before requesting new thumbnails.
// True only for a cacheable, same-size cover retained from this load.
int32_t aud_reader_home_cover_retained(const AudReader *reader, uint32_t index);
int32_t aud_reader_track_support(const AudReader *reader);
int32_t aud_page_recent_sort(const AudPage *page);
uint32_t aud_page_index(const AudPage *page); // actual zero-based cursor index
uint64_t aud_page_token(const AudPage *page); // Same nonzero value = identical cached page
uint32_t aud_page_people(const AudPage *page); // 0 books, 256 authors, 512 narrators
uint32_t aud_page_order(const AudPage *page); // 0 relevance, 4 title, 16 recent
int32_t aud_page_grid(const AudPage *page); // Current profile and section, 0 list / 1 covers
// Value snapshot for local rows only. Zero state for any other page.
// Separate transfer bytes (0..10000, -1 unknown) from aud_page_progress.
// played is the last local activity in ms, until is the grant end in seconds.
typedef struct AudLocalCard {
    int32_t state, bytes_fraction;
    int64_t played, until;
    int32_t due, local_only, resolved; // resolved != 0 when local details are available
} AudLocalCard;
AudLocalCard aud_page_local(const AudPage *page, uint32_t index);
int64_t aud_page_duration(const AudPage *page, uint32_t index); // whole book ms, 0 if unknown
// Group in the homepage response. 0 ordinary page or legacy fallback,
// 1 listening, 2 recently added, 3 continue a series.
uint32_t aud_page_home_group(const AudPage *page, uint32_t index);
// Indicates a shortcut to open and play. The album still checks authorization.
int32_t aud_page_quick_play(const AudPage *page, uint32_t index);
// Only the explicit completed flag on an authenticated book card. It can
// differ from reaching the end of a local file or being near the end.
int32_t aud_page_completed(const AudPage *page, uint32_t index);
int32_t aud_page_progress(const AudPage *page, uint32_t index); // 0..10000 or -1
int32_t aud_page_has_next(const AudPage *page);
// Online rows use a UUID and display metadata in aud_page_author. Demo rows use aud_page_id.
const char *aud_page_item_id(const AudPage *page, uint32_t index);
int32_t aud_page_favorite(const AudPage *page, uint32_t index); // -1 unknown, 0 no, 1 yes
// A successful catalog write updates the current row's expected value.
// The shelf itself still needs refreshing because membership can change.
int32_t aud_reader_favorite(AudReader *reader, const char *item_id, int32_t value);
// Album and chapter strings, offsets and the large cover belong to AudAlbum.
// Copy before freeing. Only a separately requested thumbnail needs aud_image_free.
typedef struct AudAlbum AudAlbum;
typedef struct AudImage AudImage;
// Starts or polls a background /me read. Copy the borrowed name before any
// other call. NULL with pending=1 means poll again, otherwise use a fallback.
const char *aud_reader_poll_identity(AudReader *reader, int32_t *pending);
// Owned, confirmed account photo only (never a draft). Release with aud_image_free.
AudImage *aud_reader_account_picture(const AudReader *reader);
// User-selected image, at most 16 MiB. Returns a borrowed local preview panel.
// A separate explicit save operation is required to transmit the cropped pixels.
const char *aud_reader_avatar_preview(AudReader *reader, const char *key, const uint8_t *bytes, uint32_t length);
AudImage *aud_reader_avatar(const AudReader *reader); // owned PNG/JPEG copy, release with aud_image_free
AudAlbum *aud_reader_album(AudReader *reader, const char *item_id);
// Poll deferred art and skip settings on the same reader queue. Pending=1
// requests another poll. Copy only matching artwork and the current skip rule.
// Release a non-NULL snapshot with aud_album_free, even when still pending.
AudAlbum *aud_reader_poll_album(AudReader *reader, int32_t *pending);
// Play an eligible visible row, preserving the current page. Own and free
// the returned playback snapshot with aud_album_free. Probe is for tests.
AudAlbum *aud_reader_play_shelf(AudReader *reader, const char *item_id, int32_t probe);
// Browsing and search leave the current player running. Reopen the current
// playback snapshot in the detail view without starting another session.
typedef struct AudQueue {
    uint32_t number, total; // one based, zero when not in a queue
    int32_t track, can_extend;
} AudQueue;
AudQueue aud_reader_queue(const AudReader *reader);
/* total counts loaded entries. The queue can fetch more on demand. */
int32_t aud_reader_queue_has_more(const AudReader *reader);
// After a natural end, open the next valid entry of an explicit collection.
// Also consume a pending previous/next selection; copy aud_reader_playing on change.
// Returns -1 on failure, 0 when finished, 1 when a new item has started.
int32_t aud_reader_advance(AudReader *reader);
// Nonzero when the current player's jacket arrived or was withdrawn after
// the initial snapshot. Check after status and copy aud_reader_playing on
// change. Reset the native revision to zero on a new playback snapshot.
uint64_t aud_reader_jacket_revision(const AudReader *reader);
AudAlbum *aud_reader_playing(AudReader *reader); // copy without changing the browsing selection
AudAlbum *aud_reader_reopen(AudReader *reader);
int32_t aud_reader_is_current(const AudReader *reader);
const char *aud_album_text(const AudAlbum *album, uint32_t field); // 0 title, 1 credits, 2 summary, 3 play restriction, 4 album/version key
int64_t aud_album_duration(const AudAlbum *album);
int64_t aud_album_target(const AudAlbum *album); // shared ms, -1 absent, -2 stale
uint32_t aud_album_count(const AudAlbum *album);
const char *aud_album_chapter(const AudAlbum *album, uint32_t index);
int64_t aud_album_offset(const AudAlbum *album, uint32_t index);
int64_t aud_album_chapter_end(const AudAlbum *album, uint32_t index);
// Stateless. Pass the original one-based chapter number, even when sorting in reverse.
int32_t aud_chapter_matches(uint32_t number, const char *label, const char *query);
uint32_t aud_album_tint(const AudAlbum *album); // packed 0xRRGGBB, read on the background queue
// Source cover only. Both images are borrowed until aud_album_free.
const AudImage *aud_album_cover(const AudAlbum *album);
// Prefer the real cover. Fall back to an in-memory illustration for display.
const AudImage *aud_album_jacket(const AudAlbum *album);
// Small blurred cover, borrowed until aud_album_free. NULL if no readable cover.
const AudImage *aud_album_backdrop(const AudAlbum *album);
void aud_album_free(AudAlbum *album);
// Local transfer item/version key from a panel. Does not change the shelf
// selection or access the network. Free a non-null result with aud_image_free.
AudImage *aud_reader_transfer_cover(const AudReader *reader, const char *key);
AudImage *aud_reader_thumbnail(AudReader *reader, const char *item_id);
// Native UI: nonblocking, page-scoped alternative. First-row warming is a
// no-op unless on an unmetered network with caching enabled and Home open.
void aud_reader_warm_home(AudReader *reader);
/* Also accepts a reading/ ticket from this reader's current list or notebook.
   Treat it as opaque. A refreshed panel invalidates the previous requests. */
uint64_t aud_reader_request_thumbnail(AudReader *reader, const char *item_id);
// Poll a nonzero token on the reader queue while pending=1. On completion
// (pending=0) the optional image belongs to the caller. Page changes cancel.
AudImage *aud_reader_poll_thumbnail(AudReader *reader, uint64_t token, int32_t *pending);
uint32_t aud_image_size(const AudImage *image);
const uint8_t *aud_image_bytes(const AudImage *image); // encoded image, or raw BGRA for glass
void aud_image_free(AudImage *image);

// Immutable optical background. Independent of the reader and thread-safe.
// Embedded scenes 0 day, 1 night, 2 sign-in, 3 featured. For 4 pass tightly
// packed, opaque BGRA8 and dimensions. For 5 pass a bounded cover or album backdrop PNG.
// Source 6 takes the same input as 4 for application sheets and keeps only
// a filtered pyramid. aud_glass_pixels returns its smaller, blurred base.
// Sources 7 and 8 are the light and dark bundled material samples.
// Input is copied during the call. Never sample text fields on the login page.
typedef struct AudGlassScene AudGlassScene;
AudGlassScene *aud_glass_scene(uint32_t source, const uint8_t *bytes, uint32_t size, uint32_t width, uint32_t height);
// Borrow the existing tide wallpaper and current cover (up to 480 x 480).
// Styles 0 day, 1 night, 2 listening room, 3/4 light/dark transport,
// 5/6 light/dark mini player, sampled from the current playing jacket.
// Free the result with aud_glass_free.
AudGlassScene *aud_glass_album(const AudGlassScene *tide, const AudGlassScene *cover, uint32_t style);
// The home banner adapts to the viewport aspect ratio and optional current
// cover. Both inputs are borrowed. Free the result with aud_glass_free.
AudGlassScene *aud_glass_banner(const AudGlassScene *bay, const AudGlassScene *cover, float ratio, uint32_t dark);
void aud_glass_free(AudGlassScene *scene);
// Top row first. The scene owns this image until aud_glass_free.
const AudImage *aud_glass_pixels(const AudGlassScene *scene, uint32_t *width, uint32_t *height);
typedef struct AudGlassLens {
    uint32_t width, height; // output pixels, including shadow inset on all sides
    float scale; // pixels per point or effective pixel
    float left, top; // top-left of output in scene points, y increases downward
    float scene_width, scene_height; // displayed scene extent, in points
    float radius, inset; // points
    uint32_t role; // 0 control, 1 rail, 2 player, 3 sheet, 4 login, 5 selection,
                   // 6 primary, 7 inverse, 8 album, 9 slider thumb, 10 field, 11 time readout,
                   // 12 jacket edge, 13 current line, 14 transport group, 15 play key,
                   // 16 travelling control highlight, 17 selected item, 18 hovered item
                   // 19 shelf cover with inset for shadow, aspect-fill crop computed from scene
                   // 20 pale banner action, 21 floating audio tools, 22 selected preset
                   // 23 translucent pointer reflection (8..384 px), never redraws the cover
                   // 24 album backlight, 25 focus backlight. Origin relative to the visible
                   // cover rectangle. Use its visible size as scene extent and its corner radius.
                   // 26 playback key in aspect-filled cover coordinates, 27 preview line
                   // 28 moving cover, inset = flight phase (0..1), 8..512 px per side
                   // 29 light only, same coordinates as 24/25, inset = 1 for focus
                   // 30 mini window, 31 floating control group
                   // 32 settings rail, 33 inset row, 34 moving category lens
                   // 35 material sample loupe (use with sources 7 and 8)
                   // 36 browse controls, 37 search palette, 38 scope selection, 39 selection bar
    uint32_t dark;
} AudGlassLens;
// Owned, top-down premultiplied BGRA8. Free with aud_image_free. On a null
// return the caller keeps the standard native appearance.
AudImage *aud_glass_render(const AudGlassScene *scene, AudGlassLens lens);
// Normalized edge illumination from aud_reader_status_levels, no clock or state.
double aud_glass_light_level(uint64_t history);
// A native editor over a moving refractive background. All inputs normalized
// to 0..1. Wave = 0 or 1 at rest. The scene never contains any editable text.
typedef struct AudFinderLight { float focus, pointer, hover, wave; } AudFinderLight;
AudImage *aud_glass_finder(const AudGlassScene *scene, AudGlassLens field, AudFinderLight light);
// 144 x 144 premultiplied BGRA, underneath the native initial of a contributor.
AudImage *aud_glass_portrait(uint32_t seed);
// 256 x 312 text-free placeholder print. Cache by edition modulo 12 only.
AudImage *aud_glass_bookplate(uint32_t edition);
// 640 x 120 translucent BGRA reflection of a sanitized thumbnail.
AudImage *aud_glass_catalog_reflection(const AudGlassScene *cover, uint32_t dark);
// Magnifier over the illustrated shelf. Signed pointer coordinates -1..1.
AudImage *aud_glass_catalog(float x, float y, uint32_t dark); // 480 x 288 BGRA
// Local edition and status seal, owned 240 x 192 premultiplied BGRA.
// AudDownload state, 0..10000 byte fraction (-1 unknown), 0..1 hover lift.
AudImage *aud_glass_transfer(int32_t state, int32_t progress, float lift, uint32_t dark);
// Glass list jacket (0) or ribbon notebook (1). Same size and ownership.
AudImage *aud_glass_stationery(uint32_t kind, float lift, uint32_t dark);
// Same artwork while pending. A scan takes 2.6 seconds and returns to rest.
AudImage *aud_glass_searching(float seconds, uint32_t dark);
// A 120 x 120 premultiplied BGRA plate underneath a native symbol.
// 0 lagoon, 1 iris, 2 blue, 3 orange, 4 rose, 5 leaf, 6 slate.
// Owned, free with aud_image_free. Unsupported palettes return null.
AudImage *aud_glass_badge(uint32_t palette);
// 144 x 144 BGRA clock at local minute 0..1439. -1 draws a moon.
// Only presentation. Free with aud_image_free.
AudImage *aud_glass_alarm(int32_t minutes);
// Decorative sound preset mark (row order), not a level measurement.
// 96 x 60 premultiplied BGRA. Owned, free with aud_image_free.
AudImage *aud_glass_sound_mark(uint32_t index, uint32_t dark);
AudImage *aud_glass_thumb(uint32_t dark); // owned BGRA8, 72 x 44, includes the track under the thumb

// Exact spring response. Preserve velocity on retarget. dt is in seconds.
// A negative dt or a pause >= 250 ms settles the motion immediately.
typedef struct AudGlassSpring { double value, velocity; } AudGlassSpring;
#define AUD_SPRING_CONTROL 0u
#define AUD_SPRING_LIGHT 1u
#define AUD_SPRING_PRESS 2u
#define AUD_SPRING_NAV 3u
#define AUD_SPRING_LEAVE 4u
#define AUD_SPRING_READING 5u
AudGlassSpring aud_glass_step(AudGlassSpring state, double goal, double dt, uint32_t curve);

// Native text and buttons stay attached to absolute cue indices. Dimensions
// are logical points. The two spring positions use fractional line indices.
// Keep one additional row at either end while scrolling.
typedef struct AudGlassLines {
    int32_t first, visible;
    double stride, extra, headline, body, foot;
} AudGlassLines;
typedef struct AudGlassLine {
    double top, height, weight, opacity;
} AudGlassLine;
// Presentation only. Pass the next caption start in ms, or -1 for
// chapters and the last cue. Returns -1 outside the highlighted interval.
double aud_glass_cue_fraction(int64_t at, int64_t start, int64_t end, int64_t next);
AudGlassLines aud_glass_lines(double width, double height, uint32_t percent, int32_t count, int32_t focus);
AudGlassLine aud_glass_line(AudGlassLines layout, int32_t index, double origin, double focus);
// Cumulative pointer movement in points, positive down. No playback command.
typedef struct AudGlassPull { int32_t index; double origin, emphasis; } AudGlassPull;
AudGlassPull aud_glass_pull(AudGlassLines layout, int32_t count, int32_t anchor, double dy, int32_t animate);

// Owned 384 x 36 premultiplied BGRA strip. The presentation follows
// line speed (lines per second), and requires no separate animation clock.
AudImage *aud_glass_reading_rim(void);
// Above and below extend the background only, in viewport points.
typedef struct AudGlassRim { double x, width, opacity, above, below; } AudGlassRim;
AudGlassRim aud_glass_rim_pose(double width, double velocity, double remaining, double focus, double stride);

// 156 x 96 premultiplied BGRA pixels. Phase goes from off (0) to on (1).
// Only replaces the visible switch, not native input or accessibility.
AudImage *aud_glass_switch(float phase, float press, float hover, uint32_t dark);

// Native sliders still own focus, capture, range, keyboard and value.
// Raster dimensions are pixels. Padding is measured in points at scale.
// Velocity only deforms the grip. The marker always stays at the true value.
typedef struct AudGlassTrack {
    uint32_t width, height;
    float scale, padding, value, preview; // normalized values, preview < 0 hides the pointer
    float hover, press, velocity;        // [0,1], [0,1] and [-1,1]
    uint32_t dark, steps;                // steps = 0 for a media timeline
} AudGlassTrack;
// The optional borrowed marks are up to 512 chapter starts in [0,1].
// Returns an owned BGRA image. Release with aud_image_free.
AudImage *aud_glass_track(AudGlassTrack track, const float *marks, uint32_t count);
// Compact native seek bar for one cue or chapter. Same ownership as above.
AudImage *aud_glass_cue_track(AudGlassTrack track);

// Same ownership. The additional pins are up to 512 sorted bookmark
// positions normalized to the visible span. A chapter or queued episode
// retains the normalized [from, until) from aud_skip_window. Full = [0,1).
AudImage *aud_glass_timeline(AudGlassTrack track, const float *marks, uint32_t count,
                            const float *pins, uint32_t pin_count, float from, float until);

// Shift-drag works in the local time of the book, chapter or queued track.
// Positions and durations are milliseconds. dx is a logical-pixel delta.
int64_t aud_fine_position(int64_t duration, int64_t anchor, double dx);
// Owned 512 x 48 premultiplied BGRA. Release with aud_image_free.
AudImage *aud_glass_ruler(int64_t duration, int64_t at, int64_t anchor, uint32_t glass);

// White play/pause foreground with a brief glint and a separate buffering
// arc. Returns an owned 96 x 96 premultiplied BGRA image. Pass the previous
// visible mix (0 play ... 1 pause) to reverse without jumping. elapsed_ms < 0
// settles immediately. After 480 ms only state 1 (buffering) needs ticks.
AudImage *aud_glass_play(int32_t state, float from, int32_t elapsed_ms, float *current);

typedef struct AudStatus {
    int32_t state; // -1 error, 0 stopped, 1 loading, 2 playing, 3 paused, 4 ended
    int64_t position;
    int64_t duration;
    uint64_t audible; // non-silent frames consumed
} AudStatus;
// Whole-book milliseconds. -1 resumes at the last applicable server/local position.
// probe=1 is an explicit silent clock for automated decoder tests only.
int32_t aud_reader_play(AudReader *reader, int64_t at, int32_t probe);
// -2 unsupported, -1 loading, 0 not saved, 1 saved. Tokens are scoped to one playback.
typedef struct AudHeart { uint64_t token; int32_t state; } AudHeart;
AudHeart aud_reader_heart(const AudReader *reader);
int32_t aud_reader_like(AudReader *reader, uint64_t token, int32_t save);
int32_t aud_reader_media_public(const AudReader *reader);
int32_t aud_reader_control(AudReader *reader, int32_t action, int64_t at); // 0 stop, 1 pause, 2 resume, 3 seek, 4 previous chapter, 5 next chapter, 6 seek and play
AudStatus aud_reader_status(AudReader *reader);
// Same clock and lock as aud_reader_status. Optional output receives eight
// 25 ms post-gain RMS levels (0..255, newest byte least significant).
// Zero on pause, buffering, end or error. No PCM or borrowed memory.
AudStatus aud_reader_status_levels(AudReader *reader, uint64_t *levels);
// Up to 512 recent local bookmarks on the currently playing edition,
// sorted and deduplicated in whole-book milliseconds. Borrowed until the
// next reader call. The native worker copies the array on its own queue.
typedef struct AudBookmarkTimes {
    const int64_t *times;
    uint32_t count;
} AudBookmarkTimes;
AudBookmarkTimes aud_reader_bookmark_times(AudReader *reader);

typedef struct AudDisplay {
    uint32_t theme; // 0 system, 1 light, 2 dark
    uint32_t percent; // 80-150 for reading text
    uint32_t cover; // grid width in points / effective pixels (100, 124, 156)
    uint32_t clock; // book, chapter, remaining
    uint32_t caption; // small, standard, large, extra large
} AudDisplay;
AudDisplay aud_reader_display(const AudReader *reader);
// Local to this account and device. The default is pinned and expanded
// with output reflections. These flags never go into a cloud profile.
#define AUD_MINI_LINE 1u
#define AUD_MINI_PIN 2u
#define AUD_MINI_LIGHT 4u
uint32_t aud_reader_mini_options(const AudReader *reader);
// 0 clock, 1 caption, 2 dark player, 3 single line, 4 pin, 5 output reflections.
// Kinds 2 through 5 take exactly 0 or 1.
int32_t aud_reader_remember_display(AudReader *reader, int32_t kind, uint32_t value);
typedef struct AudDelivery {
    int32_t route; // 0 pending, 1 original, 2 remux, 3 HLS, 4 download, 5 HLS decode recovery
    int32_t buffered_ms; // decoded book time beyond the current output position
} AudDelivery;
AudDelivery aud_reader_delivery(const AudReader *reader);
int32_t aud_reader_substituted(const AudReader *reader); // active local fallback after an online outage
// Chapter selections apply the intro rule. Explicit seek positions are exact.
int32_t aud_reader_chapter(AudReader *reader, int64_t at, int32_t probe);
// Transport only. Pass the playing album's text field 4 and a zero-based
// original chapter index. Keeps pause state, checks edition, rejects queues.
int32_t aud_reader_seek_playing_chapter(AudReader *reader, const char *key, uint32_t index);
// Caption snapshots and every nested string belong to the caller until free.
// 0 opens current album key (arg -1 remembered / 0 whole book / 1 current track).
// Other operations require the token of the most recent snapshot.
// 1 preview bytes, 2 save, 3 discard preview, 4 set shift in ms, 5 remove,
// 6 align original cue index with the current clock. No path is sent to Rust.
typedef struct AudCaptions AudCaptions;
typedef struct AudCaptionMeta {
    const char *token, *filename;
    int64_t origin, limit, shift;
    uint32_t track, tracks, count;
    int32_t preview;
} AudCaptionMeta;
typedef struct AudCue {
    const char *text;
    int64_t start, end;
    uint32_t index;
} AudCue;
AudCaptions *aud_reader_captions(AudReader *reader, const char *key, int32_t op, int64_t arg,
    const char *filename, const uint8_t *bytes, uint32_t length);
AudCaptionMeta aud_captions_meta(const AudCaptions *captions);
AudCue aud_captions_cue(const AudCaptions *captions, uint32_t row);
void aud_captions_free(AudCaptions *captions);

// Read-only transport indicators. Sound is account-wide. The skip rule
// belongs to the active player, independent of the browsed album.
typedef struct AudListeningTools {
    const char *effect; // static UTF-8 name, NULL for original sound. Never free.
    int32_t fast; // shorten silence
    uint32_t intro, outro; // seconds, zero when stopped
} AudListeningTools;
AudListeningTools aud_reader_listening_tools(const AudReader *reader);
typedef struct AudVolume {
    uint32_t percent;
    int32_t muted;
    int32_t disconnected;
} AudVolume;
uint32_t aud_reader_jump_seconds(const AudReader *reader);
AudVolume aud_reader_volume(const AudReader *reader);
int32_t aud_reader_set_volume(AudReader *reader,uint32_t percent,int32_t muted);

// Seconds, mm:ss or hh:mm:ss, optional 1-3 decimal places. -1 if invalid.
int64_t aud_parse_timestamp(const char *text);
typedef struct AudRepeat {
    int64_t start, end, chapter_start, chapter_end, lower, upper;
    uint32_t count, current;
} AudRepeat;
AudRepeat aud_reader_repeat(const AudReader *reader);
// Whole-book milliseconds, -1/-1 clears. Count 0 loops, current 0 means inactive.
int32_t aud_reader_set_repeat(AudReader *reader,int64_t start,int64_t end,uint32_t count);
typedef struct AudSleep {
    int32_t mode; // 0 off, 1 elapsed time, 2 chapter end, 3 timer paused playback
    uint32_t seconds;
    int64_t end_ms;
    uint32_t chapters;
    int32_t finish_chapter;
    uint32_t fade_seconds;
} AudSleep;
AudSleep aud_reader_sleep(const AudReader *reader);
// Preferences, not the active countdown. Changing or cancelling a timer
// does not change the account's theme or restart playback.
typedef struct AudTimerOptions {
    uint32_t minutes;  // last whole-minute duration, 1..360
    uint32_t chapters; // last requested count, 1..999
    uint32_t night;    // 1 = dark player independent of the shelf
} AudTimerOptions;
AudTimerOptions aud_reader_timer_options(const AudReader *reader);
// mode 0 cancel, 1 seconds (1..21600), 2 chapter count, 3 add seconds, 4 add one chapter, 5 update finish/fade without resetting time
int32_t aud_reader_set_sleep(AudReader *reader, int32_t mode, uint32_t value, int32_t finish_chapter, uint32_t fade_seconds);
// Pure preview for the active chapter or selected episode. Offsets are in
// original media milliseconds, independent of speed. No player is modified.
typedef struct AudSkipWindow {
    int64_t start, end;
    int32_t state; // -1 invalid, 0 full, 1 cuts apply, 2 too short (play in full)
} AudSkipWindow;
AudSkipWindow aud_skip_window(int64_t duration_ms, uint32_t intro, uint32_t outro);
// The draggable preview retains a positive interval. fraction is measured
// from the chosen end. Returns seconds (0..180) or -1 if not editable.
int32_t aud_skip_drag(int64_t duration_ms, uint32_t other, double fraction);
typedef struct AudGlassTrim {
    uint32_t width, height;
    float scale, start, end, pin; // normalized interval, pin < 0 hides the opening position
    float left, right;           // grip emphasis, 0..1
    uint32_t dark;
    int32_t state;               // AudSkipWindow state
} AudGlassTrim;
// Draw the preview with 20 logical points of padding at each end.
// Owned BGRA image. Release with aud_image_free.
AudImage *aud_glass_trim(AudGlassTrim spec);
typedef struct AudSkip {
    int64_t revision;
    uint32_t intro;
    uint32_t outro;
    int32_t state; // -1 unavailable, 0 confirmed, 1 pending, 2 review remote, 3 local
} AudSkip;
AudSkip aud_reader_skip(AudReader *reader);
int32_t aud_reader_set_skip(AudReader *reader, int64_t revision, uint32_t intro, uint32_t outro);
// The floating player operates on the playing book without reopening it.
// Pass aud_reader_rate(reader, 1).token from when the editor opened.
// A stopped player, changed book or new account rejects the previous token.
AudSkip aud_reader_playing_skip(AudReader *reader, uint64_t token);
int32_t aud_reader_set_playing_skip(AudReader *reader, uint64_t token, int64_t revision, uint32_t intro, uint32_t outro);
typedef struct AudProgress {
    int32_t state; // -1 error, 0 confirmed, 1 pending, 2 retry, 3 choose position, 4 history only
    uint32_t speed; // 50..300 percent in steps of 5
    int64_t local_ms;
    int64_t remote_ms;
    uint64_t token; // only valid for the displayed conflict
} AudProgress;
typedef struct AudRate {
    uint64_t token; // book and login scope, zero when no target is available
    uint32_t percent, standard;
    int32_t independent;
} AudRate;
// transport=0 addresses the selected album, 1 the active player.
// mode=0 changes the shared default, 1 sets this book, 2 restores the default.
AudRate aud_reader_rate(const AudReader *reader,int32_t transport);
int32_t aud_reader_apply_rate(AudReader *reader,int32_t transport,uint64_t token,uint32_t percent,int32_t mode);
int32_t aud_reader_speed(AudReader *reader, uint32_t percent);
AudProgress aud_reader_progress(AudReader *reader, int32_t global);
const char *aud_reader_progress_text(const AudReader *reader); // copy before polling again
int32_t aud_reader_sync(AudReader *reader, int32_t choice, uint64_t token); // 0 retry, 1 branch, 2 current
// Explicit online logout hides the offline profile. Returning from offline mode preserves it.
int32_t aud_reader_logout(AudReader *reader);
void aud_reader_free(AudReader *reader); // close session, keep offline profile available

#ifdef __cplusplus
}
#endif
#endif
