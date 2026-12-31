
// Included only in the development SDK. Document and Instance share one
// private handle table. Revisions are opaque and local to this document.
export class Document {
  static open(policy, limits, saved) {
    return invoke("open", [["data", policy], ["data", limits], ["archive", saved]], "document")
  }
  read() { return invoke("read", [["document", this]]) }
  check(base, next) { return invoke("check", [["document", this], ["base", base], ["data", next]]) }
  commit(base, next) { return invoke("commit", [["document", this], ["base", base], ["data", next]]) }
  build(base) { return invoke("build", [["document", this], ["base", base]], "bytes") }
  save(base) { return invoke("save", [["document", this], ["base", base]], "bytes") }
  dispose() { dispose(this) }
}
types.document = Document
export function checkCoverage(doc, base, receiver, required) {
  return invoke("check_coverage", [["document", doc], ["base", base], ["text", receiver], ["data", required]])
}
export function replay(doc, base, before, scope, limits) {
  return invoke("replay", [["document", doc], ["base", base], ["instance", before], ["data", scope], ["data", limits]])
}
