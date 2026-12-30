#include "model.h"
#include <memory>
#include <thread>

// All owned outputs are released through the SDK, including failure details.
struct Reply {
    Bytes bytes = empty();
    Reply() = default;
    Reply(const Reply &) = delete;
    Reply &operator=(const Reply &) = delete;
    ~Reply() { rynt_v1_bytes_drop(&bytes); }
    Bytes *out() { rynt_v1_bytes_drop(&bytes); return &bytes; }
};
template<class T, void (*Drop)(T *)>
class Handle {
    std::unique_ptr<T, decltype(Drop)> p{nullptr, Drop};
public:
    template<class Create> void open(Create create) {
        T *raw = nullptr;
        Reply r;
        REQUIRE(create(&raw, r.out()) == RYNT_V1_OK && raw && !r.bytes.len);
        p.reset(raw);
    }
    T *get() const { return p.get(); }
};
using Document = Handle<rynt_v1_document, rynt_v1_document_drop>;
using Program = Handle<rynt_v1_program, rynt_v1_program_drop>;
using Instance = Handle<rynt_v1_instance, rynt_v1_instance_drop>;

int main() {
    Buffer a, b, c, d;
    auto cfg = limits(&a), rights = policy(&b);
    Document doc;
    doc.open([&](auto out, auto r) { return rynt_v1_open(rights, cfg, empty(), out, r); });
    Reply base, first, r, packet, snapshot;
    REQUIRE(!rynt_v1_read(doc.get(), base.out()));
    REQUIRE(!rynt_v1_commit(doc.get(), revision(base.bytes), definition(&c, BIG, 0, 0), first.out()));
    verdict(first.bytes, "yes");
    const auto v1 = revision(first.bytes);
    REQUIRE(!rynt_v1_check(doc.get(), v1, definition(&c, 1, 0, 0), r.out()));
    verdict(r.bytes, "no");
    REQUIRE(!rynt_v1_check(doc.get(), v1, definition(&c, BIG, 0, 1), r.out()));
    verdict(r.bytes, "unknown");

    // Two independent proposals against exactly the same head. Only one wins.
    Reply commits[2];
    rynt_v1_status status[2] = {};
    auto submit = [&](int slot) {
        Buffer buf;
        status[slot] = rynt_v1_commit(doc.get(), v1, definition(&buf, BIG, 1 + slot, 0), commits[slot].out());
    };
    std::thread left(submit, 0), right(submit, 1);
    left.join(); right.join();
    const int won = status[0] == RYNT_V1_OK ? 0 : 1;
    REQUIRE(status[won] == RYNT_V1_OK && status[1 - won] == RYNT_V1_CONFLICT);
    verdict(commits[won].bytes, "yes");
    const auto rev = revision(commits[won].bytes);
    REQUIRE(!rynt_v1_build(doc.get(), rev, packet.out()));
    REQUIRE(!rynt_v1_check_coverage(doc.get(), rev, rynt_id("meter"), required_port(&c, "forward"), r.out()));
    verdict(r.bytes, "yes");

    Instance run;
    {
        Program program;
        program.open([&](auto out, auto err) { return rynt_v1_load(packet.bytes, cfg, out, err); });
        run.open([&](auto out, auto err) { return rynt_v1_start(program.get(), params(), out, err); });
    }
    REQUIRE(!rynt_v1_feed(run.get(), BIG + 1, events(&c, 0), r.out()));
    REQUIRE(!rynt_v1_snapshot(run.get(), snapshot.out()));
    REQUIRE(!rynt_v1_replay(doc.get(), rev, run.get(), scope(&c, 1), budget(&d, 128), r.out()));
    inspect_trace(r.bytes);
    REQUIRE(!rynt_v1_snapshot(run.get(), r.out()) && equal(snapshot.bytes, r.bytes));
    REQUIRE(!rynt_v1_step(run.get(), r.out()) && integer(rynt_field(r.bytes, "at")) == BIG);
    REQUIRE(!rynt_v1_observe(run.get(), rynt_id("meter"), r.out()));
    const auto signal = rynt_field(rynt_at(rynt_field(r.bytes, "events"), 0), "signal");
    REQUIRE(rynt_text_is(rynt_field(signal, "code"), "arithmetic"));
    puts("C++ OK: RAII, concurrent commit (one winner), coverage, replay, arithmetic fault");
}
