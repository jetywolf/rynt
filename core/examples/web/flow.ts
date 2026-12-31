import { init, Program, type Limits, type Result } from "./rynt/runtime.js"
import { Document, type Commit, type Definition, type Expr, type Revision } from "./rynt/dev.js"
import { checkCoverage, replay, type Trace } from "./rynt/diagnostics.js"

const limits: Limits = { bytes: 1_048_576n, events: 1024n, fuel: 100_000n }
const policy = { writable: "*", protect: ["meter"] } as const
const budget = { bytes: 4096n, facts: 128n }
const scope = ["sample", "idle", "asleep", "silent", "ratio", "forward", "count"]
const big = 9_007_199_254_740_993n

// The host authors a definition. "private" is independent of the protected view.
function definition(seed = big, local = 0n, addZero = false): Definition {
  const ratio: Expr = ["div", ["const", "i64", 100n],
    ["field", ["at", ["events", ["sample"]], ["const", "i64", 0n]], "value"]]
  return {
    params: {},
    inputs: { sample: { type: "i64", phase: 0n, priority: 0n } },
    timers: { idle: { first: null, phase: 0n, priority: 0n } },
    cells: {
      count: { initial: ["const", "i64", seed], write: "forward" },
      private: { initial: ["const", "i64", local] }
    },
    rules: {
      asleep: { on: ["idle"], value: ["now"], fuel: 100n },
      forward: { on: ["sample"], value: ["out", "ratio"], fuel: 500n },
      ratio: { on: ["sample"], value: addZero ? ["add", ratio, ["const", "i64", 0n]] : ratio, fuel: 10_000n },
      silent: { on: ["sample"], when: ["const", "bool", false], value: ["now"], fuel: 100n }
    },
    views: { meter: { state: { total: "count" }, events: [{ name: "done", from: "forward" }] } }
  }
}

export function assert(value: unknown, reason: string): asserts value {
  if (!value) throw new Error(reason)
}
export function take<T>(r: Result<T>): T {
  if (!r.ok) throw new Error(JSON.stringify(r.error))
  return r.value
}
function approved(c: Commit): Revision {
  assert(c.verdict === "yes", JSON.stringify(c.issues))
  return c.revision
}
export function same(a: Uint8Array, b: Uint8Array) {
  return a.length === b.length && a.every((n, i) => n === b[i])
}
function rejects(result: Result<unknown>, code: string) {
  assert(!result.ok && result.error.code === code, "expected " + code)
}
function inspect(trace: Trace) {
  const ends = new Map(trace.facts.flatMap(({ path, detail }) =>
    detail.kind === "end" ? [[path[1], detail] as const] : []))
  assert(!trace.truncated && trace.at === big, "incomplete trace")
  assert(ends.get("silent")?.outcome.kind === "guard_false", "guard")
  assert(ends.get("asleep")?.outcome.kind === "not_triggered", "subscription")
  assert(ends.get("forward")?.via === "ratio", "propagation")
  const ratio = ends.get("ratio")?.outcome
  assert(ratio?.kind === "fault" && ratio.code === "arithmetic", "origin")
  const site = trace.facts.find(f => f.detail.kind === "zero_divisor")?.path.join(".")
  assert(site === "rules.ratio.value", "division site")
  const inputs = trace.facts.flatMap(({ detail }) => detail.kind === "event" ? [detail.seq] : [])
  assert(inputs.length === 2 && inputs[0] === big && inputs[1] === big + 1n, "input order")
  return "silent=guard_false, asleep=not_triggered, forward → " + site + ", seq=" + inputs.join(",")
}

export type Exchange = { packet: Uint8Array, pending: Uint8Array, after: Uint8Array, archive: Uint8Array }

export async function exercise(module: Uint8Array | WebAssembly.Module, peer?: Exchange) {
  take(await init(module))
  const handles: { dispose(): void }[] = []
  function own<T extends { dispose(): void }>(r: Result<T>) {
    const h = take(r)
    handles.push(h)
    return h
  }
  try {
    const doc = own(Document.open(policy, limits))
    const base = take(doc.read()).revision
    rejects(doc.build(base), "denied")
    const first = approved(take(doc.commit(base, definition())))
    rejects(doc.commit(base, definition()), "conflict")
    assert(take(doc.read()).definition.timers.idle.first === null, "nullable timer")
    for (const [draft, verdict] of [[definition(1n), "no"], [definition(big, 0n, true), "unknown"]] as const) {
      assert(take(doc.check(first, draft)).verdict === verdict, verdict)
      const result = take(doc.commit(first, draft))
      assert(result.verdict === verdict && !("revision" in result), "rejection changed head")
    }
    const edited = definition(big, 1n)
    assert(take(doc.check(first, edited)).verdict === "yes", "independent edit")
    const rev = approved(take(doc.commit(first, edited)))
    rejects(doc.save(first), "conflict")
    const packet = take(doc.build(rev)), archive = take(doc.save(rev))
    const reopened = own(Document.open(policy, limits, peer?.archive ?? archive))
    rejects(reopened.build(rev), "conflict")
    assert(same(packet, take(reopened.build(take(reopened.read()).revision))), "archive")
    assert(take(checkCoverage(doc, rev, "meter", { done: "forward" })).verdict === "yes", "coverage")
    assert(take(checkCoverage(doc, rev, "meter", { done: "ratio" })).verdict === "no", "wrong writer")

    const program = own(Program.load(peer?.packet ?? packet, limits))
    assert(take(program.describe()).inputs.sample.type === "i64", "interface")
    const run = own(program.start({}))
    assert(take(replay(doc, rev, run, scope, budget)) === null, "waiting")
    take(run.feed(big + 1n, [
      { source: "sample", at: big, seq: big + 1n, value: 4n },
      { source: "sample", at: big, seq: big, value: 0n }
    ]))
    const pending = take(run.snapshot())
    rejects(replay(doc, rev, run, ["forward"], budget), "denied")
    assert(take(replay(doc, rev, run, ["idle", "asleep"], budget)) === null, "hidden batch")
    assert(take(replay(doc, rev, run, scope, { ...budget, facts: 1n }))?.truncated, "truncation")
    const trace = take(replay(doc, rev, run, scope, budget))
    assert(trace, "missing evidence")
    const explanation = inspect(trace)
    assert(same(pending, take(run.snapshot())), "replay changed live state")
    const restored = own(program.restore(peer?.pending ?? pending))
    program.dispose()
    program.dispose()
    rejects(program.describe(), "invalid")
    for (const i of [run, restored]) {
      const step = take(i.step())
      assert(step.kind === "advanced" && step.at === big, "lost precision")
      const view = take(i.observe("meter"))
      const event = view.events[0]
      assert(view.state.total === big && event.at === step.at && event.name === "done" &&
        event.signal.kind === "fault" && event.signal.code === "arithmetic", "fault delivery")
    }
    const after = take(run.snapshot())
    assert(same(after, take(restored.snapshot())) && (!peer || same(after, peer.after)), "snapshot")
    const branch = own(run.fork())
    take(branch.feed(9223372036854775807n, [{ source: "sample", at: big + 1n, seq: big + 2n, value: 4n }]))
    assert(take(branch.step()).kind === "advanced" && take(branch.observe("meter")).state.total === 25n, "recovery")
    assert(take(branch.step()).kind === "end" && same(after, take(run.snapshot())), "fork isolation")
    return { packet, archive, pending, after, explanation }
  } finally {
    for (const handle of handles.reverse()) handle.dispose()
  }
}
