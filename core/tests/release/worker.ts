import { verify } from "./check.js"
import type { Exchange } from "./flow.js"
self.onmessage = async ({ data }: MessageEvent<{
  dev: WebAssembly.Module, runtime: WebAssembly.Module, exchange: Exchange
}>) => {
  try {
    const { summary } = await verify(data.dev, data.runtime, data.exchange)
    self.postMessage("Worker OK · " + summary)
  } catch (e) { self.postMessage("Worker error " + String(e)) }
}
