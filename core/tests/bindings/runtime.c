/* Runtime-only link and ownership checks. Optional argument is the fixture root. */
#include <rynt_wire.h>
#include <assert.h>
#include <stdio.h>
#include <stdlib.h>

static rynt_v1_bytes read_file(const char *root, const char *name, uint8_t *buf, size_t cap) {
    char path[4096];
    int len = snprintf(path, sizeof path, "%s/%s", root, name);
    assert(len > 0 && (size_t)len < sizeof path);
    FILE *file = fopen(path, "rb");
    assert(file);
    size_t n = fread(buf, 1, cap, file);
    assert(n && feof(file) && !ferror(file));
    fclose(file);
    return rynt_slice(buf, n);
}
static void same(rynt_v1_bytes a, rynt_v1_bytes b) {
    assert(a.len == b.len && !memcmp(a.data, b.data, a.len));
}
int main(int argc, char **argv) {
    const char *root = argc > 1 ? argv[1] : ".";
    uint8_t p[4096], q[4096], r[4096], cfg[100];
    rynt_v1_bytes packet = read_file(root, "examples/standalone/meter.rynt", p, sizeof p);
    rynt_v1_bytes pending = read_file(root, "tests/fixtures/pending.snapshot", q, sizeof q);
    rynt_v1_bytes committed = read_file(root, "tests/fixtures/committed.snapshot", r, sizeof r);
    rynt_writer w = rynt_begin(cfg, sizeof cfg);
    rynt_record(&w, 3);
    rynt_key(&w, "bytes"); rynt_int(&w, 1048576);
    rynt_key(&w, "events"); rynt_int(&w, 1024);
    rynt_key(&w, "fuel"); rynt_int(&w, 100000);
    rynt_v1_bytes limits = rynt_finish(&w), reply;
    rynt_v1_program *program;
    rynt_v1_instance *i;
    rynt_v1_bytes_drop(NULL);
    rynt_v1_instance_drop(NULL);
    rynt_v1_program_drop(NULL);
    assert(rynt_v1_load(rynt_slice(NULL, 2), limits, &program, &reply) == RYNT_V1_INVALID);
    assert(!program && reply.len); rynt_v1_bytes_drop(&reply);
    p[5] = 2;
    assert(rynt_v1_load(packet, limits, &program, &reply) == RYNT_V1_UNSUPPORTED);
    assert(!program && reply.len); rynt_v1_bytes_drop(&reply);
    p[5] = 1;
    uint8_t bad[] = {7, 0, 0, 0, 0, 0};
    uint8_t duplicate[] = {8,2,0,0,0,1,0,0,0,'a',1,1,0,0,0,'a',1};
    for (unsigned j = 0; j < 128; ++j) {
        assert(!rynt_v1_load(packet, limits, &program, &reply));
        assert(!reply.data && !reply.len);
        assert(rynt_v1_start(program, rynt_slice(duplicate, sizeof duplicate), &i, &reply) == RYNT_V1_INVALID);
        assert(!i && rynt_text_is(rynt_field(rynt_at(reply, 0), "code"), "record_key"));
        rynt_v1_bytes_drop(&reply);
        assert(!rynt_v1_restore(program, pending, &i, &reply));
        rynt_v1_program_drop(program);
        assert(rynt_v1_feed(i, 7, rynt_slice(bad, sizeof bad), &reply) == RYNT_V1_INVALID);
        rynt_v1_bytes_drop(&reply);
        assert(rynt_v1_step(i, NULL) == RYNT_V1_INVALID);
        assert(!rynt_v1_snapshot(i, &reply)); same(pending, reply); rynt_v1_bytes_drop(&reply);
        assert(!rynt_v1_step(i, &reply)); rynt_v1_bytes_drop(&reply);
        assert(!rynt_v1_snapshot(i, &reply)); same(committed, reply);
        rynt_v1_instance_drop(i); rynt_v1_bytes_drop(&reply); rynt_v1_bytes_drop(&reply);
        assert(!reply.data && !reply.len);
    }
    w = rynt_begin(cfg, 1);
    rynt_int(&w, INT64_MIN);
    assert(w.failed && !rynt_finish(&w).len);
    puts("C runtime OK: 128 cycles, malformed input, ownership, both Rust snapshots");
}
