#include "model.h"

#define OK(expr) REQUIRE((expr) == RYNT_V1_OK)
#define DROP(b) rynt_v1_bytes_drop(&(b))

static void write_artifact(const char *dir, const char *name, Bytes data) {
    if (!dir) return;
    char path[4096];
    int n = snprintf(path, sizeof path, "%s/%s", dir, name);
    REQUIRE(n > 0 && (size_t)n < sizeof path);
    FILE *f = fopen(path, "wb");
    REQUIRE(f && fwrite(data.data, 1, data.len, f) == data.len && !fclose(f));
}

int main(int argc, char **argv) {
    const char *dir = argc > 1 ? argv[1] : NULL;
    Buffer a, b, c, d;
    Bytes cfg = limits(&a), rights = policy(&b), id = rynt_id("meter");
    rynt_v1_document *doc, *reopened;
    Bytes reply, base, first, accepted, packet, archive;

    OK(rynt_v1_open(rights, cfg, empty(), &doc, &reply));
    REQUIRE(!reply.data && !reply.len);
    OK(rynt_v1_read(doc, &base));
    OK(rynt_v1_commit(doc, revision(base), definition(&c, BIG, 0, 0), &first));
    verdict(first, "yes");
    REQUIRE(rynt_v1_build(doc, revision(base), &reply) == RYNT_V1_CONFLICT);
    REQUIRE(rynt_text_is(rynt_field(rynt_at(reply, 0), "code"), "stale_revision"));
    DROP(reply); DROP(reply); DROP(base);
    REQUIRE(!reply.data && !reply.len);

    for (int i = 0; i < 2; ++i) {
        Bytes draft = definition(&c, i ? BIG : 1, 0, i);
        OK(rynt_v1_check(doc, revision(first), draft, &reply));
        verdict(reply, i ? "unknown" : "no"); DROP(reply);
        OK(rynt_v1_commit(doc, revision(first), draft, &reply));
        verdict(reply, i ? "unknown" : "no");
        REQUIRE(!rynt_field(reply, "revision").len); DROP(reply);
    }
    Bytes edit = definition(&c, BIG, 1, 0);
    OK(rynt_v1_check(doc, revision(first), edit, &reply));
    verdict(reply, "yes"); DROP(reply);
    OK(rynt_v1_commit(doc, revision(first), edit, &accepted));
    verdict(accepted, "yes"); DROP(first);
    Bytes rev = revision(accepted);  /* borrowed from accepted */
    OK(rynt_v1_read(doc, &reply));
    REQUIRE(equal(rynt_field(reply, "definition"), edit)); DROP(reply);
    OK(rynt_v1_build(doc, rev, &packet));
    OK(rynt_v1_save(doc, rev, &archive));
    OK(rynt_v1_open(rights, cfg, archive, &reopened, &reply));
    REQUIRE(rynt_v1_build(reopened, rev, &reply) == RYNT_V1_CONFLICT); DROP(reply);
    OK(rynt_v1_read(reopened, &base));
    OK(rynt_v1_build(reopened, revision(base), &reply));
    REQUIRE(equal(reply, packet)); DROP(reply); DROP(base);
    rynt_v1_document_drop(reopened);
    OK(rynt_v1_check_coverage(doc, rev, id, required_port(&c, "forward"), &reply));
    verdict(reply, "yes"); DROP(reply);
    OK(rynt_v1_check_coverage(doc, rev, id, required_port(&c, "ratio"), &reply));
    verdict(reply, "no"); DROP(reply);

    rynt_v1_program *program;
    rynt_v1_instance *live, *copy, *branch;
    Bytes pending, after;
    OK(rynt_v1_load(packet, cfg, &program, &reply));
    OK(rynt_v1_describe(program, &reply));
    REQUIRE(rynt_field(rynt_field(reply, "inputs"), "sample").len); DROP(reply);
    OK(rynt_v1_start(program, params(), &live, &reply));
    OK(rynt_v1_feed(live, BIG + 1, events(&c, 0), &reply));
    OK(rynt_v1_snapshot(live, &pending));
    OK(rynt_v1_restore(program, pending, &copy, &reply));
    rynt_v1_program_drop(program);

    REQUIRE(rynt_v1_replay(doc, rev, live, scope(&c, 0), budget(&d, 128), &reply) == RYNT_V1_DENIED);
    DROP(reply);
    OK(rynt_v1_replay(doc, rev, live, scope(&c, 1), budget(&d, 1), &reply));
    REQUIRE(rynt_field(reply, "truncated").data[0] == 2); DROP(reply);
    OK(rynt_v1_replay(doc, rev, live, scope(&c, 1), budget(&d, 128), &reply));
    inspect_trace(reply); DROP(reply);
    OK(rynt_v1_snapshot(live, &reply));
    REQUIRE(equal(reply, pending)); DROP(reply);
    DROP(accepted); rynt_v1_document_drop(doc);

    OK(rynt_v1_step(live, &reply));
    REQUIRE(integer(rynt_field(reply, "at")) == BIG); DROP(reply);
    OK(rynt_v1_step(copy, &reply)); DROP(reply);
    OK(rynt_v1_observe(live, id, &reply));
    Bytes event = rynt_at(rynt_field(reply, "events"), 0);
    REQUIRE(integer(rynt_field(event, "at")) == BIG);
    REQUIRE(rynt_text_is(rynt_field(rynt_field(event, "signal"), "code"), "arithmetic"));
    REQUIRE(integer(rynt_field(rynt_field(reply, "state"), "total")) == BIG); DROP(reply);
    OK(rynt_v1_snapshot(live, &after));
    OK(rynt_v1_snapshot(copy, &reply)); REQUIRE(equal(after, reply)); DROP(reply);
    OK(rynt_v1_fork(live, &branch, &reply));
    OK(rynt_v1_feed(branch, INT64_MAX, events(&c, 1), &reply));
    OK(rynt_v1_step(branch, &reply)); DROP(reply);
    OK(rynt_v1_observe(branch, id, &reply));
    REQUIRE(integer(rynt_field(rynt_field(reply, "state"), "total")) == 25); DROP(reply);
    OK(rynt_v1_step(branch, &reply)); REQUIRE(rynt_text_is(rynt_field(reply, "kind"), "end")); DROP(reply);
    OK(rynt_v1_snapshot(live, &reply)); REQUIRE(equal(after, reply)); DROP(reply);

    write_artifact(dir, "packet", packet); write_artifact(dir, "archive", archive);
    write_artifact(dir, "pending", pending); write_artifact(dir, "after", after);
    DROP(packet); DROP(archive); DROP(pending); DROP(after);
    rynt_v1_instance_drop(live); rynt_v1_instance_drop(copy); rynt_v1_instance_drop(branch);
    puts("C OK: yes/no/unknown, conflict, guard_false, not_triggered, forward -> ratio, recovery=25");
    return 0;
}
