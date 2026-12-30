import type { Fields, Id, Instance, Result, Signal } from "./runtime.js"
import type { Document, Report, Revision } from "./dev.js"

export type TraceLimits = { bytes: bigint, facts: bigint }
export type Outcome =
  | { kind: "not_triggered" | "guard_false" | "upstream_silent" | "value" | "missing" }
  | { kind: "bool", value: boolean }
  | Extract<Signal, { kind: "fault" }>
export type Detail =
  | { kind: "wake" | "event", source: Id, seq: bigint, timer: boolean }
  | { kind: "event_list" | "now" | "accumulator" | "item" | "zero_divisor" }
  | { kind: "parameter" | "old" | "output", id: Id }
  | { kind: "guard" | "branch", value: boolean }
  | { kind: "list_index", index: bigint }
  | { kind: "end", outcome: Outcome, via?: Id }
  | { kind: "cell", writer: Id, written: boolean }
  | { kind: "timer", change: "held" | "expired" | "cancelled" | "armed", writer?: Id }
export type Fact = { path: readonly string[], iterations: readonly bigint[], detail: Detail }
export type Trace = { revision: Revision, at: bigint, facts: readonly Fact[], truncated: boolean }

export declare function checkCoverage(document: Document, base: Revision, receiver: Id,
  required: Fields<Id>): Result<Report>
export declare function replay(document: Document, base: Revision, before: Instance,
  scope: readonly Id[], limits: TraceLimits): Result<Trace | null>
