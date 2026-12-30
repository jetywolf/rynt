// A host that only executes programs needs runtime.d.ts alone.
import type { Diagnostic, Fields, Id, Input, Limits, Result, Shape, Value } from "./runtime.js"

export type Initial = readonly ["const", Shape, Value] | readonly ["param", Id]
export type Expr =
  | Initial | readonly ["old" | "out", Id] | readonly ["now"]
  | readonly ["if", Expr, Expr, Expr]
  | readonly ["eq" | "lt" | "add" | "sub" | "mul" | "div" | "rem", Expr, Expr]
  | readonly ["record", { readonly [field: Id]: Expr }] | readonly ["field", Expr, Id]
  | readonly ["list", Shape, readonly Expr[]] | readonly ["len", Expr]
  | readonly ["at" | "append", Expr, Expr]
  | readonly ["events", readonly Id[]]
  | readonly ["fold", Expr, Expr, Expr] | readonly ["acc"] | readonly ["item"]

export type Cell = { initial: Initial, write?: Id }
export type Timer = { first: bigint | null, phase: bigint, priority: bigint, write?: Id }
export type Rule = { on: readonly Id[], when?: Expr, value: Expr, fuel: bigint }
export type View = { state: Fields<Id>, events: readonly { name: Id, from: Id }[] }
export type Definition = {
  params: Fields<Shape>
  inputs: Fields<Input>
  timers: Fields<Timer>
  cells: Fields<Cell>
  rules: Fields<Rule>
  views: Fields<View>
}
export type Policy = { writable: "*" | readonly Id[], protect: readonly Id[] }
export type Revision = Uint8Array & { readonly __revision: unique symbol }
export type Head = { revision: Revision, definition: Definition }
export type Verdict = "yes" | "no" | "unknown"
export type Report<V extends Verdict = Verdict> = { verdict: V, issues: readonly Diagnostic[] }
export type Commit = (Report<"yes"> & { revision: Revision }) | Report<"no" | "unknown">

export declare class Document {
  private constructor()
  static open(policy: Policy, limits: Limits, saved?: Uint8Array): Result<Document>
  read(): Result<Head>
  check(base: Revision, next: Definition): Result<Report>
  commit(base: Revision, next: Definition): Result<Commit>
  build(base: Revision): Result<Uint8Array>
  save(base: Revision): Result<Uint8Array>
  dispose(): void
}
