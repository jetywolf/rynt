// One independent TypeScript project imports two isolated SDK builds.
import { exercise, assert, same, take, type Exchange } from "./flow.js"
import { init, Program, type Result } from "./runner/runtime.js"
import { Document } from "./rynt/dev.js"
import { fixtures as files } from "./files.js"

const limits = { bytes: 1_048_576n, events: 1024n, fuel: 100_000n }
function rejects(r: Result<unknown>, code: string) {
  assert(!r.ok && r.error.code === code, "expected " + code)
}
function event(source: string, at: bigint, seq: bigint, value = 0n) {
  return { source, at, seq, value }
}
function continuation(due: boolean) {
  const source = take(Program.load(files["old.rynt"], limits))
  const target = take(Program.load(files["new.rynt"], limits))
  const saved = files[due ? "due.snapshot" : "mark.snapshot"]
  rejects(target.restore(saved), "conflict")
  const old = take(source.restore(saved))
  const proof = take(source.start({}))
  try {
    const stop = due ? 5000n : 2000n
    const before = due ? 5001n : 4001n
    const log = due ? [event("mark", stop, 1n)] : new TextDecoder("utf-8", { fatal: true })
      .decode(files["journal.tsv"]).trimEnd().split("\n").map(line => {
        const [id, t, seq, n] = line.split("\t")
        return event(id, BigInt(t), BigInt(seq), BigInt(n))
      })
    // Verify the closed prefix, including every still-pending input.
    take(proof.feed(before, log))
    const step = take(proof.step())
    assert(step.kind === "advanced" && step.at === stop && same(take(proof.snapshot()), saved), "history")
    const v = take(old.observe("handoff"))
    const mark = v.events[0]
    assert(v.events.length === 1 && mark.at === stop && mark.name === "marked" &&
      mark.signal.kind === "value", "missing current mark")
    const data = mark.signal.value
    assert(typeof data === "object" && "left" in data && data.unit === "ms" && data.origin === "old" &&
      typeof data.left === "bigint" && data.left === 5000n - stop &&
      v.state.held === !due && v.state.total === 0n, "schema or clock")
    const pending = log.filter(e => e.at > stop).map(e => {
      assert(e.source === "adjust", "no pending input mapping")
      return event("delta", e.at - stop, e.seq, e.value)
    })
    const run = take(target.start({ flag: v.state.held, left: data.left }))
    try {
      take(run.feed(before - stop, [event("resume", 0n, 1n), ...pending]))
      const start = take(run.step())
      assert(start.kind === "advanced" && start.at === 0n, "resume")
      const next = take(run.observe("current"))
      assert(next.state.added === 3n && next.state.held === !due &&
        next.events.length === 1 && next.events[0].name === (due ? "expire" : "arm") &&
        next.events[0].signal.kind === "value", "startup")
      if (due) {
        const wait = take(run.step())
        assert(wait.kind === "waiting" && wait.next === null, "same-time rearm")
      } else {
        assert(same(take(run.snapshot()), files["moved.snapshot"]), "pending snapshot")
        const delta = take(run.step())
        assert(delta.kind === "advanced" && delta.at === 1200n, "mapped event")
        take(run.feed(3000n, []))
        const wait = take(run.step())
        const current = take(run.observe("current"))
        assert(wait.kind === "waiting" && wait.next === 3000n && current.state.held &&
          current.state.total === 7n, "2999 ms")
        take(run.feed(3001n, []))
        const end = take(run.step())
        assert(end.kind === "advanced" && end.at === 3000n && !take(run.observe("current")).state.held &&
          same(take(run.snapshot()), files["expired.snapshot"]), "3000 ms")
      }
      assert(same(take(old.snapshot()), saved), "original changed")
    } finally { run.dispose() }
  } finally { old.dispose(); proof.dispose(); source.dispose(); target.dispose() }
}

function batch() {
  const bytes = files["cases.rynt"]
  const program = take(Program.load(bytes, limits))
  const run = take(program.start({}))
  try {
    take(run.feed(5n, []))
    const wait = take(run.step())
    assert(wait.kind === "waiting" && wait.next === 5n, "open timestamp")
    const before = take(run.snapshot())
    const pair = [event("sample", 5n, 2n, 3n), event("sample", 5n, 1n, 2n)]
    rejects(run.feed(6n, [pair[0], { ...pair[1], at: 4n }]), "invalid")
    assert(same(before, take(run.snapshot())), "partial feed")
    take(run.feed(6n, pair))
    assert(same(take(run.snapshot()), files["batch.snapshot"]), "batch")
    const step = take(run.step())
    assert(step.kind === "advanced" && step.at === 5n, "one batch")
    const o = take(run.observe("meter"))
    const [sum, digits, schedule, fuel] = o.events.map(e => e.signal)
    assert(sum.kind === "value" && sum.value === 5n && digits.kind === "value" && digits.value === 23n &&
      schedule.kind === "fault" && schedule.code === "schedule" &&
      fuel.kind === "fault" && fuel.code === "fuel", "order or isolation")
    const fork = take(run.fork())
    try {
      take(run.feed(7n, [event("hidden", 6n, 1n)]))
      take(run.step())
      assert(take(run.observe("meter")).events.every(e => e.at === 5n), "duplicate delivery")
      for (const [i, n] of [[run, 1n], [fork, 2n]] as const) {
        take(i.feed(8n, [event("sample", 7n, 3n, n)]))
        take(i.step())
        assert(take(i.observe("meter")).state.total === 5n + n, "branch")
      }
    } finally { fork.dispose() }
    rejects(Program.load(bytes.slice(0, -1), limits), "invalid")
    const version = bytes.slice(); version[5]++
    rejects(Program.load(version, limits), "unsupported")
    const length = bytes.slice(); length.fill(255, 6, 14)
    rejects(Program.load(length, limits), "invalid")
  } finally { run.dispose(); program.dispose() }
}

export async function verify(dev: WebAssembly.Module, runtime: WebAssembly.Module, peer?: Exchange) {
  const reference = { packet: files.packet, archive: files.archive, pending: files.pending, after: files.after }
  const { explanation, ...exchange } = await exercise(dev, peer ?? reference)
  for (const k of Object.keys(reference) as (keyof Exchange)[])
    assert(same(exchange[k], reference[k]), "native exchange " + k)
  const doc = take(Document.open({ writable: "*", protect: [] }, limits, files["new.document"]))
  try {
    const rev = take(doc.read()).revision
    assert(same(take(doc.build(rev)), files["new.rynt"]), "Rust archive")
  } finally { doc.dispose() }
  take(await init(runtime))
  continuation(false)
  continuation(true)
  batch()
  return { exchange, summary: "5/23, 6/7, 3000 ms, immediate expiry, exact snapshots · " + explanation }
}
