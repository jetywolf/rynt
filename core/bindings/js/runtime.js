// No global imports or exposed Wasm memory. One SDK instance per ES module.
let wasm
const handles = new WeakMap()
const revisions = new WeakMap()
const encoder = new TextEncoder()
const decoder = new TextDecoder("utf-8", { fatal: true, ignoreBOM: true })
const codes = ["", "invalid", "unsupported", "denied", "conflict", "limit", "internal"]
const ok = value => ({ ok: true, value })
const error = (code, reason) => ({
  ok: false, error: { code, issues: [{ code: reason, message: reason.replaceAll("_", " "), path: [] }] }
})
const invalid = () => { throw new TypeError("invalid v1 input") }
const bytes = v => ArrayBuffer.isView(v) && v instanceof Uint8Array ? new Uint8Array(v) : invalid()
const int = n => typeof n === "bigint" && BigInt.asIntN(64, n) === n ? n : invalid()

export async function init(source) {
  if (wasm) return error("conflict", "already_initialized")
  try {
    const module = source instanceof WebAssembly.Module ? source : await WebAssembly.compile(bytes(source))
    if (WebAssembly.Module.imports(module).length) return error("unsupported", "wasm_imports")
    const { exports: e } = await WebAssembly.instantiate(module)
    if (!(e.memory instanceof WebAssembly.Memory) || typeof e.rynt_frame_new !== "function" ||
        typeof e.rynt_frame_drop !== "function" || e.rynt_v1_load?.length !== 4 ||
        !["describe", "start", "restore", "feed", "step", "observe", "snapshot", "fork",
          "program_drop", "instance_drop", "bytes_drop"].every(k => typeof e["rynt_v1_" + k] === "function"))
      return error("unsupported", "wasm_abi")
    if (wasm) return error("conflict", "already_initialized")
    wasm = e
    return ok(undefined)
  } catch {
    return error("invalid", "wasm_module")
  }
}

function text(value) {
  if (typeof value !== "string") invalid()
  // TextEncoder would silently replace lone surrogates with U+FFFD.
  const data = encoder.encode(value)
  if (decoder.decode(data) !== value) invalid()
  return data
}

// Canonical bare values. Artifact bytes are opaque and never visit this codec.
function encode(value) {
  let data = new Uint8Array(256), view = new DataView(data.buffer), end = 0
  function reserve(n) {
    const start = end
    end += n
    if (end > 0x7fffffff) throw new RangeError()
    if (end > data.length) {
      const next = new Uint8Array(Math.max(end, data.length * 2))
      next.set(data)
      data = next
      view = new DataView(next.buffer)
    }
    return start
  }
  function byte(n) { const i = reserve(1); data[i] = n }
  function count(n) { const i = reserve(4); view.setUint32(i, n, true) }
  function blob(b) { count(b.length); const i = reserve(b.length); data.set(b, i) }
  const seen = new Set()
  function put(v, depth) {
    if (depth > 60) throw new RangeError()
    if (v === null) return byte(0)
    if (typeof v === "boolean") return byte(v ? 2 : 1)
    if (typeof v === "bigint") {
      byte(3)
      const i = reserve(8)
      return view.setBigInt64(i, int(v), true)
    }
    if (typeof v === "number") {
      if (!Number.isFinite(v)) invalid()
      byte(4)
      const i = reserve(8)
      return view.setFloat64(i, v === 0 ? 0 : v, true)
    }
    if (typeof v === "string") { byte(5); return blob(text(v)) }
    if (ArrayBuffer.isView(v)) { byte(6); return blob(bytes(v)) }
    if (typeof v !== "object" || seen.has(v)) invalid()
    seen.add(v)
    const fields = Object.getOwnPropertyDescriptors(v)
    const keys = Reflect.ownKeys(fields)
    if (keys.some(k => typeof k !== "string" || !Object.hasOwn(fields[k], "value"))) invalid()
    if (Array.isArray(v)) {
      const n = fields.length.value
      if (keys.length !== n + 1) invalid()
      byte(7)
      count(n)
      for (let i = 0; i < n; ++i) {
        if (!Object.hasOwn(fields, i)) invalid()
        put(fields[i].value, depth + 1)
      }
    } else {
      if (Object.getPrototypeOf(v) !== null && Object.getPrototypeOf(v) !== Object.prototype) invalid()
      byte(8)
      count(keys.length)
      for (const k of keys.sort()) {
        if (!/^[A-Za-z_][A-Za-z0-9_.-]*$/.test(k)) invalid()
        blob(text(k))
        put(fields[k].value, depth + 1)
      }
    }
    seen.delete(v)
  }
  put(value, 0)
  return data.subarray(0, end)
}

function decode(data) {
  const view = new DataView(data.buffer, data.byteOffset, data.byteLength)
  let pos = 0
  function take(n) {
    const start = pos
    pos += n
    if (pos > data.length) invalid()
    return start
  }
  const count = () => view.getUint32(take(4), true)
  function blob() { const start = take(count()); return data.slice(start, pos) }
  function read() {
    switch (data[take(1)]) {
      case 0: return null
      case 1: return false
      case 2: return true
      case 3: return view.getBigInt64(take(8), true)
      case 4: return view.getFloat64(take(8), true)
      case 5: return decoder.decode(blob())
      case 6: return blob()
      case 7: return Array.from({ length: count() }, read)
      case 8: {
        const r = Object.create(null)
        for (let i = count(); i > 0; --i) r[decoder.decode(blob())] = read()
        return r
      }
      default: invalid()
    }
  }
  const result = read()
  if (pos !== data.length) invalid()
  return result
}

const types = Object.create(null)
function dispose(obj) {
  const h = handles.get(obj)
  if (!h) return
  handles.delete(obj)
  wasm["rynt_v1_" + h.type + "_drop"](h.ptr)
}
function invoke(name, args, out = "value") {
  if (!wasm) return error("invalid", "not_initialized")
  const method = wasm["rynt_v1_" + name]
  if (!method) return error("unsupported", "missing_extension")
  // Convert every host value before looking up live pointers. Conversion
  // may invoke Proxy traps, including one that disposes a handle.
  let inputs
  try {
    inputs = args.map(([type, v]) => {
      switch (type) {
        case "data": return encode(v)
        case "bytes": case "base": return bytes(v)
        case "archive": {
          if (v === undefined) return new Uint8Array()
          const data = bytes(v)
          return data.length ? data : invalid()
        }
        case "text": return text(v)
        case "i64": return int(v)
        default: return null
      }
    })
  } catch (e) {
    return e instanceof RangeError ? error("limit", "wire_size") : error("invalid", "wire_value")
  }
  let size = 16
  for (let i = 0; i < args.length; ++i) {
    if (inputs[i] === null) {
      const h = handles.get(args[i][1])
      if (!h || h.type !== args[i][0]) return error("invalid", "closed_handle")
      inputs[i] = h.ptr
    } else if (inputs[i] instanceof Uint8Array) {
      size += 8 + inputs[i].length
    }
  }
  const base = args.findIndex(([type]) => type === "base")
  if (base >= 0) {
    const token = revisions.get(args[base][1])
    if (!token || token.doc !== args[0][1] || token.data.length !== inputs[base].length ||
        token.data.some((x, i) => inputs[base][i] !== x))
      return error("conflict", "foreign_revision")
  }
  if (size > 0x7fffffff) return error("limit", "frame_size")
  const words = Math.ceil(size / 8)
  let frame = 0
  try {
    frame = wasm.rynt_frame_new(words) >>> 0
    if (!frame) return error("limit", "frame_size")
    const memory = new Uint8Array(wasm.memory.buffer)
    const view = new DataView(memory.buffer)
    // Frame starts with reply {ptr,len}, then out and reserved padding.
    // wasm32 C passes each two-word struct indirectly, aligned to 4 bytes.
    let slot = frame + 16, offset = frame + size
    const params = inputs.map(v => {
      if (!(v instanceof Uint8Array)) return v
      offset -= v.length
      memory.set(v, offset)
      view.setUint32(slot, offset, true)
      view.setUint32(slot + 4, v.length, true)
      slot += 8
      return slot - 8
    })
    if (types[out]) params.push(frame + 8)
    const status = method(...params, frame)
    // The call may grow memory and detach all previous views.
    const result = new DataView(wasm.memory.buffer)
    const address = result.getUint32(frame, true), n = result.getUint32(frame + 4, true)
    const data = new Uint8Array(result.buffer, address, n).slice()
    if (status) return { ok: false, error: { code: codes[status] ?? "internal", issues: n ? decode(data) : [] } }
    if (types[out]) {
      const obj = Object.create(types[out].prototype)
      handles.set(obj, { type: out, ptr: result.getUint32(frame + 8, true) })
      return ok(obj)
    }
    if (out === "bytes") return ok(data)
    if (out === "void") return ok(undefined)
    const value = decode(data)
    if (args[0][0] === "document" && value?.revision instanceof Uint8Array)
      revisions.set(value.revision, { doc: args[0][1], data: value.revision.slice() })
    return ok(value)
  } catch {
    return error("internal", "wasm_call")
  } finally {
    if (frame) {
      wasm.rynt_v1_bytes_drop(frame)
      wasm.rynt_frame_drop(frame, words)
    }
  }
}

export class Program {
  static load(packet, limits) { return invoke("load", [["bytes", packet], ["data", limits]], "program") }
  describe() { return invoke("describe", [["program", this]]) }
  start(params) { return invoke("start", [["program", this], ["data", params]], "instance") }
  restore(snapshot) { return invoke("restore", [["program", this], ["bytes", snapshot]], "instance") }
  dispose() { dispose(this) }
}
export class Instance {
  feed(before, events) { return invoke("feed", [["instance", this], ["i64", before], ["data", events]], "void") }
  step() { return invoke("step", [["instance", this]]) }
  observe(id) { return invoke("observe", [["instance", this], ["text", id]]) }
  snapshot() { return invoke("snapshot", [["instance", this]], "bytes") }
  fork() { return invoke("fork", [["instance", this]], "instance") }
  dispose() { dispose(this) }
}
Object.assign(types, { program: Program, instance: Instance })
