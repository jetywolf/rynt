/* A runtime-only v1 consumer. The host knows this two-event history and
 * its single checkpoint. No inspection of internal packet fields. */
#include <rynt_wire.h>
#include <stdio.h>
#include <stdlib.h>

typedef rynt_v1_bytes B;
typedef rynt_v1_instance Run;
typedef rynt_v1_program Program;
#define CHECK(test) do { if (!(test)) { fprintf(stderr,"%s:%d: %s\n",__FILE__,__LINE__,#test); exit(1); } } while (0)
#define OK(call) CHECK((call) == RYNT_V1_OK)
#define DROP(var) rynt_v1_bytes_drop(&(var))
static const char *root;
static B cfg;
static B load_bytes(const char *name, uint8_t *store) {
    char path[4096];
    int n = snprintf(path, sizeof path, "%s/%s", root, name);
    CHECK(n > 0 && (size_t)n < sizeof path);
    FILE *f = fopen(path, "rb");
    CHECK(f);
    size_t len = fread(store, 1, 4096, f);
    CHECK(len && feof(f) && !ferror(f)); fclose(f);
    return rynt_slice(store, len);
}
static void identical(B a, B b) { CHECK(a.len == b.len && !memcmp(a.data, b.data, a.len)); }
static void compare(Run *i, const char *name) {
    uint8_t data[4096];
    B out;
    OK(rynt_v1_snapshot(i, &out));
    identical(out, load_bytes(name, data)); DROP(out);
}
static int64_t number(B b) {
    int64_t x;
    CHECK(rynt_as_int(b, &x));
    return x;
}
static int boolean(B b) {
    CHECK(b.len == 1 && (*b.data == 1 || *b.data == 2));
    return *b.data == 2;
}
static void key(rynt_writer *w, const char *k, int64_t n) {
    rynt_key(w, k); rynt_int(w, n);
}
static void event(rynt_writer *w, const char *src, int64_t t, int64_t seq, int64_t x) {
    rynt_record(w, 4); key(w, "at", t); key(w, "seq", seq);
    rynt_key(w, "source"); rynt_text(w, src); key(w, "value", x);
}
static Program *program(const char *file) {
    uint8_t data[4096];
    Program *p;
    B r;
    OK(rynt_v1_load(load_bytes(file, data), cfg, &p, &r));
    return p;
}
static void feed(Run *i, int64_t t, rynt_writer *w) {
    B r;
    CHECK(!w->failed);
    OK(rynt_v1_feed(i, t, rynt_finish(w), &r));
    CHECK(!r.len);
}
static void wait_until(Run *i, int64_t bound, int64_t next) {
    uint8_t data[5];
    rynt_writer w = rynt_begin(data, sizeof data);
    rynt_list(&w, 0); feed(i, bound, &w);
    B r;
    OK(rynt_v1_step(i, &r));
    CHECK(rynt_text_is(rynt_field(r, "kind"), "waiting"));
    CHECK(number(rynt_field(r, "before")) == bound && number(rynt_field(r, "next")) == next);
    DROP(r);
}
static void advance(Run *i, int64_t t) {
    B r;
    OK(rynt_v1_step(i, &r));
    CHECK(rynt_text_is(rynt_field(r, "kind"), "advanced") && number(rynt_field(r, "at")) == t);
    DROP(r);
}
static B observe(Run *i, const char *id) {
    B r; OK(rynt_v1_observe(i, rynt_id(id), &r)); return r;
}
static B delivery_signal(B view, size_t n) {
    return rynt_field(rynt_at(rynt_field(view, "events"), n), "signal");
}

static void continuation(int due) {
    uint8_t saved[4096], journal[4096], data[512];
    Program *old = program("old.rynt"), *next = program("new.rynt");
    const char *name = due ? "due.snapshot" : "mark.snapshot";
    const int64_t stop = due ? 5000 : 2000;
    B snap = load_bytes(name, saved), r;
    Run *previous, *run, *proof;
    CHECK(rynt_v1_restore(next, snap, &run, &r) == RYNT_V1_CONFLICT && !run); DROP(r);
    OK(rynt_v1_restore(old, snap, &previous, &r));
    /* This fixture has no external requests. Validate its complete input log
     * before mapping the only unconsumed adjustment to the new time origin. */
    if (!due) identical(load_bytes("journal.tsv", journal), rynt_id("mark\t2000\t1\t0\nadjust\t3200\t1\t7\n"));
    rynt_writer w = rynt_begin(data, sizeof data);
    rynt_record(&w, 0); OK(rynt_v1_start(old, rynt_finish(&w), &proof, &r));
    w = rynt_begin(data, sizeof data);
    rynt_list(&w, due ? 1 : 2); event(&w, "mark", stop, 1, 0);
    if (!due) event(&w, "adjust", 3200, 1, 7);
    feed(proof, due ? 5001 : 4001, &w); advance(proof, stop); compare(proof, name);
    rynt_v1_instance_drop(proof);
    B view = observe(previous, "handoff"), mark = rynt_at(rynt_field(view, "events"), 0);
    CHECK(rynt_text_is(rynt_field(mark, "name"), "marked") && number(rynt_field(mark, "at")) == stop);
    B fields = rynt_field(delivery_signal(view, 0), "value");
    CHECK(rynt_text_is(rynt_field(fields, "unit"), "ms") && rynt_text_is(rynt_field(fields, "origin"), "old"));
    int64_t left = number(rynt_field(fields, "left"));
    int held = boolean(rynt_field(rynt_field(view, "state"), "held"));
    CHECK(left == 5000 - stop && held == !due); DROP(view);
    w = rynt_begin(data, sizeof data);
    rynt_record(&w, 2); rynt_key(&w, "flag"); rynt_bool(&w, held); key(&w, "left", left);
    OK(rynt_v1_start(next, rynt_finish(&w), &run, &r));
    w = rynt_begin(data, sizeof data);
    rynt_list(&w, due ? 1 : 2); event(&w, "resume", 0, 1, 0);
    if (!due) event(&w, "delta", 3200 - stop, 1, 7);
    feed(run, due ? 1 : 4001 - stop, &w); advance(run, 0);
    view = observe(run, "current");
    CHECK(number(rynt_field(rynt_field(view, "state"), "added")) == 3);
    CHECK(rynt_text_is(rynt_field(rynt_at(rynt_field(view, "events"), 0), "name"), due ? "expire" : "arm"));
    CHECK(!rynt_at(rynt_field(view, "events"), 1).len);
    CHECK(boolean(rynt_field(rynt_field(view, "state"), "held")) == held); DROP(view);
    if (due) {
        OK(rynt_v1_step(run, &r));
        B next_time = rynt_field(r, "next");
        CHECK(next_time.len == 1 && *next_time.data == 0); DROP(r);
    } else {
        compare(run, "moved.snapshot");
        advance(run, 1200); wait_until(run, 3000, 3000);
        view = observe(run, "current");
        CHECK(boolean(rynt_field(rynt_field(view, "state"), "held")));
        CHECK(number(rynt_field(rynt_field(view, "state"), "total")) == 7); DROP(view);
        w = rynt_begin(data, sizeof data); rynt_list(&w, 0); feed(run, 3001, &w);
        advance(run, 3000); compare(run, "expired.snapshot");
    }
    compare(previous, name);
    rynt_v1_instance_drop(run); rynt_v1_instance_drop(previous);
    rynt_v1_program_drop(old); rynt_v1_program_drop(next);
}

static void cases(void) {
    uint8_t data[512], raw[4096];
    Program *p = program("cases.rynt"), *bad;
    Run *i, *branch;
    B r, old;
    rynt_writer w = rynt_begin(data, sizeof data);
    rynt_record(&w, 0); OK(rynt_v1_start(p, rynt_finish(&w), &i, &r));
    wait_until(i, 5, 5); OK(rynt_v1_snapshot(i, &old));
    for (int t = 4; t <= 5; ++t) {
        w = rynt_begin(data, sizeof data); rynt_list(&w, 2);
        event(&w, "sample", 5, 2, 3); event(&w, "sample", t, 1, 2);
        if (t == 4) {
            CHECK(rynt_v1_feed(i, 6, rynt_finish(&w), &r) == RYNT_V1_INVALID); DROP(r);
            OK(rynt_v1_snapshot(i, &r)); identical(old, r); DROP(r); DROP(old);
        } else feed(i, 6, &w);
    }
    compare(i, "batch.snapshot"); advance(i, 5);
    old = observe(i, "meter");
    CHECK(number(rynt_field(delivery_signal(old, 0), "value")) == 5 && number(rynt_field(delivery_signal(old, 1), "value")) == 23);
    CHECK(rynt_text_is(rynt_field(delivery_signal(old, 2), "code"), "schedule"));
    CHECK(rynt_text_is(rynt_field(delivery_signal(old, 3), "code"), "fuel"));
    OK(rynt_v1_restore(p, load_bytes("batch.snapshot", raw), &branch, &r));
    advance(branch, 5); r = observe(branch, "meter"); identical(old, r); DROP(r);
    rynt_v1_instance_drop(branch);
    OK(rynt_v1_fork(i, &branch, &r));
    w = rynt_begin(data, sizeof data); rynt_list(&w, 1); event(&w, "hidden", 6, 1, 1);
    feed(i, 7, &w); advance(i, 6);
    r = observe(i, "meter"); identical(old, r); DROP(r); DROP(old);
    for (int n = 1; n <= 2; ++n) {
        Run *run = n == 1 ? i : branch;
        w = rynt_begin(data, sizeof data); rynt_list(&w, 1); event(&w, "sample", 7, 3, n);
        feed(run, 8, &w); advance(run, 7); r = observe(run, "meter");
        CHECK(number(rynt_field(rynt_field(r, "state"), "total")) == 5 + n); DROP(r);
    }
    B bytes = load_bytes("cases.rynt", raw);
    CHECK(rynt_v1_load(rynt_slice(raw, bytes.len - 1), cfg, &bad, &r) == RYNT_V1_INVALID); DROP(r);
    raw[5] = 2; CHECK(rynt_v1_load(bytes, cfg, &bad, &r) == RYNT_V1_UNSUPPORTED); DROP(r);
    raw[5] = 1; memset(raw + 6, 255, 8);
    CHECK(rynt_v1_load(bytes, cfg, &bad, &r) == RYNT_V1_INVALID); DROP(r);
    rynt_v1_instance_drop(branch); rynt_v1_instance_drop(i); rynt_v1_program_drop(p);
}
int main(int argc, char **argv) {
    CHECK(argc == 2); root = argv[1];
    uint8_t data[100];
    rynt_writer w = rynt_begin(data, sizeof data);
    rynt_record(&w, 3); key(&w,"bytes",1048576); key(&w,"events",1024); key(&w,"fuel",100000);
    cfg = rynt_finish(&w);
    continuation(0); continuation(1); cases();
    puts("Native runtime OK: Rust ledger, 5/23, 6/7, 3000 ms, immediate expiry, exact snapshots");
    return 0;
}
