import { exercise } from "./flow.js"
const status = document.querySelector("pre")!
try {
  const module = await WebAssembly.compileStreaming(fetch("./rynt/rynt.wasm"))
  const { explanation, ...files } = await exercise(module)
  status.textContent = "Main OK · " + explanation
  const worker = new Worker(new URL("./worker.js", import.meta.url), { type: "module" })
  worker.onmessage = e => {
    status.textContent += "\n" + e.data
    worker.terminate()
  }
  worker.onerror = e => { status.textContent += "\nWorker error · " + e.message }
  worker.postMessage({ module, files }, Object.values(files).map(b => b.buffer))
} catch (e) {
  status.textContent = "Main error · " + String(e)
}
