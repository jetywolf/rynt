import { exercise, type Exchange } from "./flow.js"
self.onmessage = async ({ data }: MessageEvent<{ module: WebAssembly.Module, files: Exchange }>) => {
  try {
    const result = await exercise(data.module, data.files)
    self.postMessage("Worker OK · " + result.explanation)
  } catch (e) {
    self.postMessage("Worker error · " + String(e))
  }
}
