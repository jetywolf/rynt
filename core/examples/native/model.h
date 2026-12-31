#ifndef RYNT_EXAMPLE_MODEL_H
#define RYNT_EXAMPLE_MODEL_H

#include <rynt_diagnostics.h>
#include <rynt_wire.h>
#include <stdio.h>
#include <stdlib.h>

#define BIG INT64_C(9007199254740993)
#define REQUIRE(x) do { if (!(x)) { fprintf(stderr, "%s:%d: %s\n", __FILE__, __LINE__, #x); exit(1); } } while (0)
typedef rynt_v1_bytes Bytes;
typedef struct { uint8_t data[2048]; } Buffer;
static inline Bytes empty(void) { return rynt_slice(NULL, 0); }
static inline Bytes finish(const rynt_writer *w) {
    REQUIRE(!w->failed);
    return rynt_finish(w);
}
static inline int equal(Bytes a, Bytes b) {
    return a.len == b.len && (!a.len || !memcmp(a.data, b.data, a.len));
}
static inline int64_t integer(Bytes b) {
    int64_t n;
    REQUIRE(rynt_as_int(b, &n));
    return n;
}
static inline Bytes revision(Bytes head) {
    Bytes token = rynt_body(rynt_field(head, "revision"));
    REQUIRE(token.len);
    return token;
}
static inline void verdict(Bytes report, const char *expected) {
    REQUIRE(rynt_text_is(rynt_field(report, "verdict"), expected));
}
static inline void put_field(rynt_writer *w, const char *name, const char *s) {
    rynt_key(w, name); rynt_text(w, s);
}
static inline void put_number(rynt_writer *w, const char *name, int64_t n) {
    rynt_key(w, name); rynt_int(w, n);
}
static inline void literal(rynt_writer *w, int64_t n) {
    rynt_list(w, 3); rynt_text(w, "const"); rynt_text(w, "i64"); rynt_int(w, n);
}
static inline void rule(rynt_writer *w, const char *name, const char *source, int64_t fuel, int guard) {
    rynt_key(w, name); rynt_record(w, guard ? 4 : 3);
    put_number(w, "fuel", fuel);
    rynt_key(w, "on"); rynt_list(w, 1); rynt_text(w, source);
    rynt_key(w, "value");
}

// Author the same model as the TypeScript example, directly in C.
// Record keys are ordered. Lists retain their original operand order.
static inline Bytes definition(Buffer *buf, int64_t seed, int64_t local, int add_zero) {
    rynt_writer storage = rynt_begin(buf->data, sizeof buf->data);
    rynt_writer *w = &storage;
    rynt_record(w, 6);
    rynt_key(w, "cells"); rynt_record(w, 2);
      rynt_key(w, "count"); rynt_record(w, 2);
      rynt_key(w, "initial"); literal(w, seed); put_field(w, "write", "forward");
      rynt_key(w, "private"); rynt_record(w, 1);
      rynt_key(w, "initial"); literal(w, local);
    rynt_key(w, "inputs"); rynt_record(w, 1);
      rynt_key(w, "sample"); rynt_record(w, 3);
      put_number(w, "phase", 0); put_number(w, "priority", 0); put_field(w, "type", "i64");
    rynt_key(w, "params"); rynt_record(w, 0);
    rynt_key(w, "rules"); rynt_record(w, 4);
      rule(w, "asleep", "idle", 100, 0);
        rynt_list(w, 1); rynt_text(w, "now");
      rule(w, "forward", "sample", 500, 0);
        rynt_list(w, 2); rynt_text(w, "out"); rynt_text(w, "ratio");
      rule(w, "ratio", "sample", 10000, 0);
        if (add_zero) { rynt_list(w, 3); rynt_text(w, "add"); }
        rynt_list(w, 3); rynt_text(w, "div"); literal(w, 100);
          rynt_list(w, 3); rynt_text(w, "field");
            rynt_list(w, 3); rynt_text(w, "at");
              rynt_list(w, 2); rynt_text(w, "events"); rynt_list(w, 1); rynt_text(w, "sample");
              literal(w, 0);
            rynt_text(w, "value");
        if (add_zero) literal(w, 0);
      rule(w, "silent", "sample", 100, 1);
        rynt_list(w, 1); rynt_text(w, "now");
        rynt_key(w, "when"); rynt_list(w, 3); rynt_text(w, "const"); rynt_text(w, "bool"); rynt_bool(w, 0);
    rynt_key(w, "timers"); rynt_record(w, 1);
      rynt_key(w, "idle"); rynt_record(w, 3);
      rynt_key(w, "first"); rynt_null(w); put_number(w, "phase", 0); put_number(w, "priority", 0);
    rynt_key(w, "views"); rynt_record(w, 1);
      rynt_key(w, "meter"); rynt_record(w, 2);
      rynt_key(w, "events"); rynt_list(w, 1); rynt_record(w, 2);
        put_field(w, "from", "forward"); put_field(w, "name", "done");
      rynt_key(w, "state"); rynt_record(w, 1); put_field(w, "total", "count");
    return finish(w);
}

static inline Bytes limits(Buffer *b) {
    rynt_writer w = rynt_begin(b->data, sizeof b->data);
    rynt_record(&w, 3);
    put_number(&w, "bytes", 1048576); put_number(&w, "events", 1024); put_number(&w, "fuel", 100000);
    return finish(&w);
}
static inline Bytes policy(Buffer *b) {
    rynt_writer w = rynt_begin(b->data, sizeof b->data);
    rynt_record(&w, 2);
    rynt_key(&w, "protect"); rynt_list(&w, 1); rynt_text(&w, "meter");
    put_field(&w, "writable", "*");
    return finish(&w);
}
static inline Bytes params(void) {
    static const uint8_t none[] = {8, 0, 0, 0, 0};
    return rynt_slice(none, sizeof none);
}
static inline Bytes scope(Buffer *b, int closed) {
    const char *ids[] = {"forward", "sample", "idle", "asleep", "silent", "ratio", "count"};
    rynt_writer w = rynt_begin(b->data, sizeof b->data);
    size_t n = closed ? 7 : 1;
    rynt_list(&w, n);
    for (size_t i = 0; i < n; ++i) rynt_text(&w, ids[i]);
    return finish(&w);
}
static inline Bytes budget(Buffer *b, int64_t facts) {
    rynt_writer w = rynt_begin(b->data, sizeof b->data);
    rynt_record(&w, 2); put_number(&w, "bytes", 4096); put_number(&w, "facts", facts);
    return finish(&w);
}
static inline Bytes required_port(Buffer *b, const char *rule_id) {
    rynt_writer w = rynt_begin(b->data, sizeof b->data);
    rynt_record(&w, 1); put_field(&w, "done", rule_id);
    return finish(&w);
}
static inline void event(rynt_writer *w, int64_t at, int64_t seq, int64_t value) {
    rynt_record(w, 4); put_number(w, "at", at); put_number(w, "seq", seq);
    put_field(w, "source", "sample"); put_number(w, "value", value);
}
static inline Bytes events(Buffer *b, int recovery) {
    rynt_writer w = rynt_begin(b->data, sizeof b->data);
    rynt_list(&w, recovery ? 1 : 2);
    if (recovery) {
        event(&w, BIG + 1, BIG + 2, 4);
    } else {
        event(&w, BIG, BIG + 1, 4);
        event(&w, BIG, BIG, 0);
    }
    return finish(&w);
}

static inline void inspect_trace(Bytes trace) {
    REQUIRE(integer(rynt_field(trace, "at")) == BIG);
    REQUIRE(rynt_field(trace, "truncated").data[0] == 1);
    Bytes facts = rynt_field(trace, "facts");
    int seen = 0, inputs = 0;
    for (size_t i = 0; ; ++i) {
        Bytes f = rynt_at(facts, i);
        if (!f.len) break;
        Bytes path = rynt_field(f, "path"), id = rynt_at(path, 1);
        Bytes detail = rynt_field(f, "detail"), kind = rynt_field(detail, "kind");
        if (rynt_text_is(kind, "event")) {
            REQUIRE(integer(rynt_field(detail, "seq")) == BIG + inputs);
            ++inputs;
        }
        if (rynt_text_is(kind, "zero_divisor") && rynt_text_is(id, "ratio")
            && rynt_text_is(rynt_at(path, 2), "value")) seen |= 1;
        if (!rynt_text_is(kind, "end")) continue;
        Bytes outcome = rynt_field(detail, "outcome");
        if (rynt_text_is(id, "forward") && rynt_text_is(rynt_field(detail, "via"), "ratio")) seen |= 2;
        if (rynt_text_is(id, "ratio") && rynt_text_is(rynt_field(outcome, "code"), "arithmetic")) seen |= 4;
        if (rynt_text_is(id, "silent") && rynt_text_is(rynt_field(outcome, "kind"), "guard_false")) seen |= 8;
        if (rynt_text_is(id, "asleep") && rynt_text_is(rynt_field(outcome, "kind"), "not_triggered")) seen |= 16;
    }
    REQUIRE(seen == 31 && inputs == 2);
}
#endif
