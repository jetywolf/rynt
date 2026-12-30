/* Compile this example against the runtime SDK alone. */
#include <rynt_wire.h>
#include <stdio.h>
#include <stdlib.h>

#define REQUIRE(x) do { if (!(x)) { fprintf(stderr, "Failed at line %d: %s\n", __LINE__, #x); exit(1); } } while (0)
#define CALL(expr) do { rynt_v1_status code = (expr); if (code != RYNT_V1_OK) { \
    fprintf(stderr, "ABI status %u at line %d\n", (unsigned)code, __LINE__); \
    rynt_v1_bytes_drop(&reply); goto done; } } while (0)

static void number(rynt_writer *w, const char *name, int64_t x) {
    rynt_key(w, name);
    rynt_int(w, x);
}

int main(int argc, char **argv) {
    if (argc != 2) {
        fprintf(stderr, "Supply the path to the sample meter.rynt\n");
        return 2;
    }
    uint8_t packet[4096], buffer[256];
    FILE *f = fopen(argv[1], "rb");
    REQUIRE(f);
    size_t len = fread(packet, 1, sizeof packet, f);
    REQUIRE(len && !ferror(f) && feof(f) && !fclose(f));

    int result = 1;
    rynt_v1_program *p = NULL;
    rynt_v1_instance *run = NULL;
    rynt_v1_bytes reply = {NULL, 0};
    rynt_writer w = rynt_begin(buffer, sizeof buffer);
    rynt_record(&w, 3);
    number(&w, "bytes", 1048576);
    number(&w, "events", 1024);
    number(&w, "fuel", 100000);
    REQUIRE(!w.failed);
    CALL(rynt_v1_load(rynt_slice(packet, len), rynt_finish(&w), &p, &reply));
    w = rynt_begin(buffer, sizeof buffer);
    rynt_record(&w, 0);
    CALL(rynt_v1_start(p, rynt_finish(&w), &run, &reply));
    w = rynt_begin(buffer, sizeof buffer);
    rynt_list(&w, 2);
    for (int i = 2; i > 0; --i) {
        rynt_record(&w, 4);
        number(&w, "at", 5);
        number(&w, "seq", i);
        rynt_key(&w, "source");
        rynt_text(&w, "sample");
        number(&w, "value", i + 1);
    }
    REQUIRE(!w.failed);
    CALL(rynt_v1_feed(run, 6, rynt_finish(&w), &reply));
    rynt_v1_bytes_drop(&reply);
    CALL(rynt_v1_step(run, &reply));
    REQUIRE(rynt_text_is(rynt_field(reply, "kind"), "advanced"));
    rynt_v1_bytes_drop(&reply);
    CALL(rynt_v1_observe(run, rynt_id("meter"), &reply));
    int64_t total;
    REQUIRE(rynt_as_int(rynt_field(rynt_field(reply, "state"), "total"), &total));
    REQUIRE(total == 5);
    rynt_v1_bytes_drop(&reply);
    puts("Runtime C OK: meter.total = 5");
    result = 0;
done:
    if (run) rynt_v1_instance_drop(run);
    if (p) rynt_v1_program_drop(p);
    return result;
}
