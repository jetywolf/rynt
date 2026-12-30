// Initialize once per ES module. All subsequent calls are synchronous.
export declare function init(source: Uint8Array | WebAssembly.Module): Promise<Result<void>>
export type Id = string
export type Fields<T> = { readonly [id: Id]: T }
export type Shape = "bool" | "i64" | "f64" | "text" | "bytes"
  | { readonly list: Shape } | { readonly fields: Fields<Shape> }
export type Value = boolean | bigint | number | string | Uint8Array
  | readonly Value[] | { readonly [field: Id]: Value }

export type Code = "invalid" | "unsupported" | "denied" | "conflict" | "limit" | "internal"
export type Diagnostic = { code: string, path: readonly string[], message: string }
export type Result<T> =
  | { ok: true, value: T }
  | { ok: false, error: { code: Code, issues: readonly Diagnostic[] } }

export type Limits = { bytes: bigint, events: bigint, fuel: bigint }
export type Input = { type: Shape, phase: bigint, priority: bigint }
export type Interface = {
  params: Fields<Shape>
  inputs: Fields<Input>
  views: Fields<{ state: Fields<Shape>, events: readonly { name: Id, type: Shape }[] }>
}
export type Event = { at: bigint, source: Id, seq: bigint, value: Value }
export type Step =
  | { kind: "advanced", at: bigint }
  | { kind: "waiting", before: bigint, next: bigint | null }
  | { kind: "end" }
export type Signal =
  | { kind: "value", value: Value }
  | { kind: "missing" }
  | { kind: "fault", code: "fuel" | "arithmetic" | "schedule" | "bounds" }
export type Delivery = { at: bigint, name: Id, signal: Signal }
export type Observation = { state: Fields<Value>, events: readonly Delivery[] }

export declare class Program {
  private constructor()
  static load(packet: Uint8Array, limits: Limits): Result<Program>
  describe(): Result<Interface>
  start(params: Fields<Value>): Result<Instance>
  restore(snapshot: Uint8Array): Result<Instance>
  dispose(): void
}

export declare class Instance {
  private constructor()
  feed(before: bigint, events: readonly Event[]): Result<void>
  step(): Result<Step>
  observe(receiver: Id): Result<Observation>
  snapshot(): Result<Uint8Array>
  fork(): Result<Instance>
  dispose(): void
}
