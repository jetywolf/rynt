import { readFile, writeFile } from "node:fs/promises"
import { exercise } from "./flow.js"
const module = await readFile(new URL("./rynt/rynt.wasm", import.meta.url))
const { explanation, ...files } = await exercise(module)
console.log("TypeScript / Node OK", explanation)
if (process.argv[2]) {
  for (const [name, data] of Object.entries(files)) await writeFile(process.argv[2] + "/" + name, data)
}
