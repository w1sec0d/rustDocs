// WebSocket sync. On every (re)connect: send our version, apply what the
// server has that we lack, then push what we have that the server lacks.
// That covers everything typed while offline; no separate outbox is needed.

import type { Op } from './binding'
import type { WasmDoc } from './pkg/rustdocs_wasm.js'

export type Status = 'connecting' | 'online' | 'offline'

type ServerMsg = { type: 'welcome'; ops: Op[]; version: unknown } | { type: 'ops'; ops: Op[] }

export class Sync {
  private ws: WebSocket | null = null
  private ready = false
  private retry = 250
  private timer: number | undefined

  constructor(
    private url: string,
    private crdt: WasmDoc,
    private onRemote: (opsJson: string) => void,
    private onStatus: (s: Status) => void,
  ) {
    window.addEventListener('offline', () => this.disconnect())
    window.addEventListener('online', () => this.connect())
  }

  connect(): void {
    clearTimeout(this.timer)
    if (this.ws || !navigator.onLine) {
      if (!navigator.onLine) this.onStatus('offline')
      return
    }
    this.onStatus('connecting')
    const ws = new WebSocket(this.url)
    this.ws = ws
    ws.onopen = () => ws.send(JSON.stringify({ type: 'hello', version: JSON.parse(this.crdt.version()) }))
    ws.onmessage = (ev) => {
      const msg: ServerMsg = JSON.parse(ev.data)
      if (msg.type === 'welcome') {
        if (msg.ops.length) this.onRemote(JSON.stringify(msg.ops))
        const mine = this.crdt.ops_since(JSON.stringify(msg.version))
        if (mine !== '[]') ws.send(`{"type":"ops","ops":${mine}}`)
        this.ready = true
        this.retry = 250
        this.onStatus('online')
      } else if (msg.type === 'ops') {
        this.onRemote(JSON.stringify(msg.ops))
      }
    }
    ws.onclose = () => {
      if (this.ws !== ws) return
      this.ws = null
      this.ready = false
      this.onStatus(navigator.onLine ? 'connecting' : 'offline')
      if (navigator.onLine) {
        this.timer = window.setTimeout(() => this.connect(), this.retry)
        this.retry = Math.min(this.retry * 2, 4000)
      }
    }
  }

  disconnect(): void {
    clearTimeout(this.timer)
    const ws = this.ws
    this.ws = null
    this.ready = false
    ws?.close()
    this.onStatus('offline')
  }

  send(ops: Op[]): void {
    if (this.ready && this.ws && ops.length) this.ws.send(JSON.stringify({ type: 'ops', ops }))
  }
}
