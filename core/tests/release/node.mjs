import { readFile, writeFile } from "node:fs/promises"
import { verify } from "./check.js"
const load = async name => WebAssembly.compile(await readFile(new URL("./" + name + "/rynt.wasm", import.meta.url)))
const { exchange, summary } = await verify(await load("rynt"), await load("runner"))
console.log("Node OK · " + summary)
if (process.argv[2]) {
  for (const [key, value] of Object.entries(exchange)) await writeFile(process.argv[2] + "/" + key, value)
}
