import { verify } from "./check.js"
const panel = document.querySelector("pre")!
async function load(folder: string) {
  return WebAssembly.compileStreaming(fetch("./" + folder + "/rynt.wasm"))
}
try {
  const [dev, runtime] = await Promise.all([load("rynt"), load("runner")])
  const { exchange, summary } = await verify(dev, runtime)
  panel.textContent = "Main OK · " + summary
  const worker = new Worker(new URL("./worker.js", import.meta.url), { type: "module" })
  worker.onmessage = e => {
    panel.textContent += "\n" + e.data
    worker.terminate()
  }
  worker.onerror = e => { panel.textContent += "\nWorker error " + e.message }
  worker.postMessage({ dev, runtime, exchange }, Object.values(exchange).map(v => v.buffer))
} catch (e) { panel.textContent = "Main error " + String(e) }
