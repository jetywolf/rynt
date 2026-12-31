// Call example() after init() in the development SDK. The host owns all I/O.
import { Program, type Limits, type Result } from "./runtime.js"
import { Document, type Commit, type Definition, type Revision } from "./dev.js"

function take<T>(r: Result<T>): T {
  if (!r.ok) throw new Error(r.error.code)
  return r.value
}

function accepted(c: Commit): Revision {
  if (c.verdict !== "yes") throw new Error(c.verdict)
  return c.revision
}

const limits: Limits = { bytes: 1_048_576n, events: 1024n, fuel: 100_000n }
const counter: Definition = {
  params: {},
  inputs: { sample: { type: "i64", phase: 0n, priority: 0n } },
  timers: {},
  cells: { sum: { initial: ["const", "i64", 0n], write: "accumulate" } },
  rules: {
    accumulate: {
      on: ["sample"], fuel: 10_000n,
      value: ["fold", ["events", ["sample"]], ["old", "sum"],
        ["add", ["acc"], ["field", ["item"], "value"]]]
    }
  },
  views: { meter: { state: { total: "sum" }, events: [{ name: "updated", from: "accumulate" }] } }
}

export function example() {
  const handles: { dispose(): void }[] = []
  function own<T extends { dispose(): void }>(result: Result<T>): T {
    const handle = take(result)
    handles.push(handle)
    return handle
  }

  try {
    const doc = own(Document.open({ writable: "*", protect: [] }, limits))
    const base = take(doc.read()).revision
    const v1 = accepted(take(doc.commit(base, counter)))
    const p = own(Program.load(take(doc.build(v1)), limits))
    const live = own(p.start({}))

    take(live.feed(6n, [
      { at: 5n, source: "sample", seq: 2n, value: 3n },
      { at: 5n, source: "sample", seq: 1n, value: 2n }
    ]))
    const saved = take(live.snapshot()) // the batch is still pending
    const step = take(live.step())
    if (step.kind !== "advanced" || step.at !== 5n) throw new Error("missing batch")
    const updated = take(live.observe("meter"))
    if (updated.events.length !== 1 || updated.events[0]?.at !== step.at) throw new Error("delivery")

    // Explore another input without changing the selected run.
    const branch = own(live.fork())
    take(branch.feed(7n, [{ at: 6n, source: "sample", seq: 3n, value: 2n }]))
    take(branch.step())
    if (take(branch.observe("meter")).state.total !== 7n) throw new Error("branch")

    // Commit an edited initial value. The running instance still uses v1.
    const next: Definition = {
      ...counter, cells: { sum: { initial: ["const", "i64", 100n], write: "accumulate" } }
    }
    const report = take(doc.check(v1, next))
    if (report.verdict !== "yes") throw new Error(report.verdict)
    const v2 = accepted(take(doc.commit(v1, next)))
    const packet = take(doc.build(v2))
    const edited = own(Program.load(packet, limits))
    const preview = own(edited.start({}))
    if (take(preview.observe("meter")).state.total !== 100n) throw new Error("preview")

    // Compare the replay without dispatching any external requests.
    const replay = own(p.restore(saved))
    if (take(replay.step()).kind !== "advanced") throw new Error("missing replay")
    for (const instance of [live, replay]) {
      if (take(instance.observe("meter")).state.total !== 5n) throw new Error("sum")
    }
    return { packet, updated }
  } finally {
    for (const handle of handles.reverse()) handle.dispose()
  }
}
