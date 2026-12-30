#ifndef RYNT_V1_WIRE_H
#define RYNT_V1_WIRE_H

/* Optional C99 / C++11 helpers for the public v1 structured value encoding.
 * Writers borrow bounded caller storage. Counts and ascending ASCII key order
 * are checked by the SDK on admission. Readers borrow an SDK reply, so copy
 * anything (e.g. revision contents) needed after bytes_drop. Never inspect
 * packets, snapshots or archives with these functions. */
#include "rynt.h"
#include <string.h>
#include <math.h>

typedef struct { uint8_t *data; size_t len, capacity; int failed; } rynt_writer;
static inline rynt_v1_bytes rynt_slice(const void *data, size_t n) {
    rynt_v1_bytes b = { (const uint8_t *)data, n };
    return b;
}
static inline rynt_v1_bytes rynt_id(const char *s) { return rynt_slice(s, strlen(s)); }
static inline rynt_writer rynt_begin(void *buffer, size_t capacity) {
    rynt_writer w = { (uint8_t *)buffer, 0, capacity, 0 };
    return w;
}
static inline rynt_v1_bytes rynt_finish(const rynt_writer *w) {
    return w->failed ? rynt_slice(NULL, 0) : rynt_slice(w->data, w->len);
}
static inline void rynt_put(rynt_writer *w, const void *src, size_t n) {
    if (w->failed || n > w->capacity - w->len) { w->failed = 1; return; }
    if (n) memcpy(w->data + w->len, src, n);
    w->len += n;
}
static inline void rynt_tag(rynt_writer *w, uint8_t tag) { rynt_put(w, &tag, 1); }
static inline void rynt_le(rynt_writer *w, uint64_t x, unsigned n) {
    while (n--) { rynt_tag(w, (uint8_t)x); x >>= 8; }
}
static inline void rynt_count(rynt_writer *w, size_t n) {
    if (n > UINT32_MAX) w->failed = 1;
    rynt_le(w, n, 4);
}
static inline void rynt_null(rynt_writer *w) { rynt_tag(w, 0); }
static inline void rynt_bool(rynt_writer *w, int b) { rynt_tag(w, b ? 2 : 1); }
static inline void rynt_int(rynt_writer *w, int64_t n) {
    rynt_tag(w, 3); rynt_le(w, (uint64_t)n, 8);
}
static inline void rynt_float(rynt_writer *w, double n) {
    uint64_t bits = 0;
    if (sizeof n != sizeof bits || !isfinite(n)) { w->failed = 1; return; }
    if (n != 0) memcpy(&bits, &n, sizeof bits);
    rynt_tag(w, 4); rynt_le(w, bits, 8);
}
static inline void rynt_key(rynt_writer *w, const char *s) {
    size_t n = strlen(s);
    rynt_count(w, n); rynt_put(w, s, n);
}
static inline void rynt_text(rynt_writer *w, const char *s) {
    rynt_tag(w, 5); rynt_key(w, s);
}
static inline void rynt_text_n(rynt_writer *w, const char *s, size_t n) {
    rynt_tag(w, 5); rynt_count(w, n); rynt_put(w, s, n);
}
static inline void rynt_bytes(rynt_writer *w, rynt_v1_bytes b) {
    rynt_tag(w, 6); rynt_count(w, b.len); rynt_put(w, b.data, b.len);
}
static inline void rynt_list(rynt_writer *w, size_t n) { rynt_tag(w, 7); rynt_count(w, n); }
static inline void rynt_record(rynt_writer *w, size_t n) { rynt_tag(w, 8); rynt_count(w, n); }

/* An empty slice denotes a missing/wrongly typed value. Encoded protocol null
 * is one byte. List indices and record fields return whole encoded values. */
static inline uint64_t rynt_read_le(const uint8_t *p, unsigned n) {
    uint64_t v = 0;
    while (n) v = (v << 8) | p[--n];
    return v;
}
static inline int rynt_take(rynt_v1_bytes *b, size_t n) {
    if (n > b->len) return 0;
    b->data += n; b->len -= n;
    return 1;
}
static inline int rynt_take_count(rynt_v1_bytes *b, size_t *n) {
    if (b->len < 4) return 0;
    *n = (size_t)rynt_read_le(b->data, 4);
    return rynt_take(b, 4);
}
static inline int rynt_skip(rynt_v1_bytes *b, unsigned depth) {
    size_t n, len;
    if (!b->len || depth > 80) return 0;
    uint8_t tag = b->data[0];
    rynt_take(b, 1);
    if (tag <= 2) return 1;
    if (tag <= 4) return rynt_take(b, 8);
    if (tag > 8 || !rynt_take_count(b, &n)) return 0;
    if (tag <= 6) return rynt_take(b, n);
    while (n--) {
        if (tag == 8 && (!rynt_take_count(b, &len) || !rynt_take(b, len))) return 0;
        if (!rynt_skip(b, depth + 1)) return 0;
    }
    return 1;
}
static inline rynt_v1_bytes rynt_lookup(rynt_v1_bytes b, const char *key, size_t index) {
    size_t n, len;
    rynt_v1_bytes none = rynt_slice(NULL, 0);
    if (!b.len || *b.data != (key ? 8 : 7)) return none;
    rynt_take(&b, 1);
    if (!rynt_take_count(&b, &n)) return none;
    for (size_t i = 0; i < n; ++i) {
        int match = i == index;
        if (key) {
            if (!rynt_take_count(&b, &len) || len > b.len) return none;
            match = strlen(key) == len && !memcmp(b.data, key, len);
            rynt_take(&b, len);
        }
        rynt_v1_bytes item = b;
        if (!rynt_skip(&b, 0)) return none;
        if (match) return rynt_slice(item.data, item.len - b.len);
    }
    return none;
}
static inline rynt_v1_bytes rynt_field(rynt_v1_bytes b, const char *key) { return rynt_lookup(b, key, 0); }
static inline rynt_v1_bytes rynt_at(rynt_v1_bytes b, size_t i) { return rynt_lookup(b, NULL, i); }
static inline rynt_v1_bytes rynt_body(rynt_v1_bytes b) {
    size_t n;
    if (b.len && (*b.data == 5 || *b.data == 6) && rynt_take(&b, 1)
        && rynt_take_count(&b, &n) && n == b.len) return b;
    return rynt_slice(NULL, 0);
}
static inline int rynt_text_is(rynt_v1_bytes b, const char *s) {
    if (!b.len || *b.data != 5) return 0;
    b = rynt_body(b);
    return b.data && b.len == strlen(s) && !memcmp(b.data, s, b.len);
}
static inline int rynt_as_int(rynt_v1_bytes b, int64_t *out) {
    if (b.len != 9 || b.data[0] != 3) return 0;
    uint64_t bits = rynt_read_le(b.data + 1, 8);
    *out = bits <= INT64_MAX ? (int64_t)bits : -1 - (int64_t)~bits;
    return 1;
}
static inline int rynt_as_float(rynt_v1_bytes b, double *out) {
    if (b.len != 9 || b.data[0] != 4 || sizeof *out != 8) return 0;
    uint64_t bits = rynt_read_le(b.data + 1, 8);
    memcpy(out, &bits, 8);
    return 1;
}
#endif
