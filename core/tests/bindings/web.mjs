// Run with "node tests/bindings/web.mjs" after building both SDK profiles.
import assert from "node:assert/strict"
import { readFileSync } from "node:fs"
import * as runtime from "../../target/sdk/runtime/rynt/runtime.js"
import { init, Program } from "../../target/sdk/dev/rynt/runtime.js"
import { Document } from "../../target/sdk/dev/rynt/dev.js"
import { replay } from "../../target/sdk/dev/rynt/diagnostics.js"

const limits = { bytes: 1_048_576n, events: 1024n, fuel: 100_000n }
const policy = { writable: "*", protect: [] }
const read = path => new Uint8Array(readFileSync(path))
const meter = read("examples/standalone/meter.rynt")
const pending = read("tests/fixtures/pending.snapshot")
const committed = read("tests/fixtures/committed.snapshot")
function take(r) {
  assert.equal(r.ok, true, r.error && JSON.stringify(r.error))
  return r.value
}
function fails(r, code) {
  assert.equal(r.ok, false)
  assert.equal(r.error.code, code)
  assert.ok(r.error.issues.length)
}

for (const [profile, sdk] of [["runtime", runtime], ["dev", { init, Program }]]) {
  const module = new WebAssembly.Module(read("target/sdk/" + profile + "/rynt/rynt.wasm"))
  assert.equal(WebAssembly.Module.imports(module).length, 0)
  const symbols = WebAssembly.Module.exports(module).map(v => v.name)
  for (const name of ["open", "build", "commit", "read", "save", "check", "replay", "check_coverage", "document_drop"])
    assert.equal(symbols.includes("rynt_v1_" + name), profile === "dev")
  const P = sdk.Program
  fails(P.load(meter, limits), "invalid")
  take(await sdk.init(module))
  fails(await sdk.init(module), "conflict")
  const changed = meter.slice()
  changed[5]++
  fails(P.load(changed, limits), "unsupported")
  fails(P.load(committed, limits), "invalid")
  fails(P.load(meter, { ...limits, bytes: 1n }), "limit")
  fails(P.load(meter, { ...limits, events: 1 }), "invalid")
  for (let n = 0; n < 128; n++) {
    const p = take(P.load(meter, limits))
    const i = take(p.restore(pending))
    p.dispose()
    p.dispose()
    fails(p.describe(), "invalid")
    const old = take(i.snapshot())
    fails(i.feed(2n ** 63n, []), "invalid")
    fails(i.feed(8, []), "invalid")
    fails(i.feed(8n, [{ source: "sample", at: 6n, seq: 3n, value: 1 }]), "invalid")
    assert.deepEqual(take(i.snapshot()), pending)
    assert.equal(take(i.step()).at, 5n)
    assert.deepEqual(old, pending)
    assert.deepEqual(take(i.snapshot()), committed)
    assert.equal(take(i.step()).next, null)
    assert.equal(take(i.observe("meter")).state.total, 5n)
    i.dispose()
    i.dispose()
    fails(i.step(), "invalid")
  }
}

const doc = take(Document.open(policy, limits))
const { revision: rev, definition: draft } = take(doc.read())
const cell = (type, v) => ({ initial: ["const", type, v] })
const extra = { ...draft, mystery: {} }
fails(doc.check(rev, extra), "invalid")
fails(doc.commit(rev, { ...draft, timers: { t: { first: 2n ** 63n - 1n, phase: 0n, priority: 0n } } }), "invalid")
fails(Document.open(policy, limits, new Uint8Array()), "invalid")
const cycle = { ...draft, inputs: { x: { type: "bool", phase: 0n, priority: 0n } },
  rules: { r: { on: ["x"], fuel: 100n, value: ["out", "r"] } } }
assert.equal(take(doc.check(rev, cycle)).verdict, "no")
assert.equal(take(doc.commit(rev, cycle)).verdict, "no")
let getterCalls = 0
const getter = { ...draft, get cells() { ++getterCalls; return {} } }
fails(doc.check(rev, getter), "invalid")
assert.equal(getterCalls, 0)
const recursive = []
recursive.push(recursive)
for (const v of [recursive, new Array(3), Symbol(), "\ud800", null, Infinity, NaN, 2n ** 63n, -(2n ** 63n) - 1n])
  fails(doc.check(rev, { ...draft, cells: { test: cell("i64", v) } }), "invalid")
assert.deepEqual(take(doc.read()).revision, rev)

// Grow linear memory, preserve unusual valid keys/text, exercise nested wire
// values and mutation of caller-owned buffers on both sides of the boundary.
const large = new Uint8Array(240_000).fill(123)
const fields = { ["__proto__"]: "bytes", label: "text", items: { list: "f64" }, min: "i64", flag: "bool" }
const input = { ["__proto__"]: large, label: "\ufeff测试\0😀", items: [-0, 0.5, Number.MIN_VALUE], min: -(2n ** 63n), flag: false }
const definition = { ...draft, cells: { k: cell({ fields }, input) },
  views: { read: { state: { result: "k" }, events: [] } } }
const head = take(doc.commit(rev, definition))
assert.equal(head.verdict, "yes")
large.fill(0)
const packet = take(doc.build(head.revision))
// A packet can fit when its enclosing editable Head would not. No head swap.
const tiny = take(Document.open(policy, { ...limits, bytes: BigInt(packet.length) }))
const start = take(tiny.read())
fails(tiny.commit(start.revision, definition), "limit")
assert.deepEqual(take(tiny.read()), start)
tiny.dispose()
const p = take(Program.load(packet, limits))
packet.fill(0)
const i = take(p.start({}))
const value = () => take(i.observe("read")).state.result
const out = value()
assert.equal(Object.getPrototypeOf(out), null)
assert.equal(out.label, input.label)
assert.deepEqual(out.items, [0, 0.5, Number.MIN_VALUE])
assert.equal(out.min, input.min)
assert.equal(out.flag, false)
assert.equal(out.__proto__.at(-1), 123)
out.__proto__.fill(88)
assert.equal(value().__proto__[0], 123)
const stale = take(doc.read()).revision
stale[0] ^= 1
fails(doc.save(stale), "conflict")
const oldPacket = take(Program.load(meter, limits))
const oldRun = take(oldPacket.start({}))
const foreign = take(Document.open(policy, limits))
fails(foreign.save(head.revision), "conflict")
const next = take(doc.commit(head.revision, { ...draft,
  inputs: { ping: { type: "i64", phase: 0n, priority: 0n } },
  rules: { hear: { on: ["ping"], fuel: 50n, value: ["now"] } } }))
assert.equal(next.verdict, "yes")
const budget = { facts: 40n, bytes: 2048n }
fails(replay(doc, head.revision, i, ["hear", "ping"], budget), "conflict")
fails(replay(doc, next.revision, oldRun, ["hear", "ping"], budget), "conflict")
fails(p.restore(pending), "conflict")
fails(replay(doc, next.revision, oldRun, ["missing"], { facts: 1n, bytes: 1n }), "denied")
const confused = runtime.Instance.prototype.step
fails(confused.call(i), "invalid")
const disposed = new Proxy({}, { ownKeys() { oldRun.dispose(); return [] } })
fails(oldRun.feed(1n, [disposed]), "invalid")
for (const handle of [doc, foreign, p, i, oldPacket, oldRun]) handle.dispose()
fails(doc.read(), "invalid")
console.log("JS OK: both profiles, Rust snapshots, 256 lifecycles, typed input, failure isolation and independent buffers")
