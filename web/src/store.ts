// Local replica in IndexedDB: an append-only op log per document. Writes are
// batched into one transaction per tick instead of one per keystroke.

import type { Op } from './binding'

const DB_NAME = 'rustdocs'
const STORE = 'ops'

function req<T>(r: IDBRequest<T>): Promise<T> {
  return new Promise((resolve, reject) => {
    r.onsuccess = () => resolve(r.result)
    r.onerror = () => reject(r.error)
  })
}

export class OpStore {
  private queue: Op[] = []
  private flushing: Promise<void> = Promise.resolve()
  private scheduled = false

  private constructor(private db: IDBDatabase, private doc: string) {}

  static async open(doc: string): Promise<OpStore> {
    const open = indexedDB.open(DB_NAME, 1)
    open.onupgradeneeded = () => {
      const store = open.result.createObjectStore(STORE, { autoIncrement: true })
      store.createIndex('doc', 'doc')
    }
    return new OpStore(await req(open), doc)
  }

  /** Stored ops in the order they were written (causal order). */
  async load(): Promise<Op[]> {
    const tx = this.db.transaction(STORE, 'readonly')
    const rows: { doc: string; op: Op }[] = await req(tx.objectStore(STORE).index('doc').getAll(this.doc))
    return rows.map((r) => r.op)
  }

  append(ops: Op[]): void {
    if (ops.length === 0) return
    this.queue.push(...ops)
    if (this.scheduled) return
    this.scheduled = true
    queueMicrotask(() => {
      this.scheduled = false
      const batch = this.queue
      this.queue = []
      this.flushing = this.flushing.then(
        () =>
          new Promise<void>((resolve, reject) => {
            const tx = this.db.transaction(STORE, 'readwrite')
            const store = tx.objectStore(STORE)
            for (const op of batch) store.add({ doc: this.doc, op })
            tx.oncomplete = () => resolve()
            tx.onerror = () => reject(tx.error)
          }),
      )
    })
  }

  /** Resolves once everything appended so far is durable. */
  async flushed(): Promise<void> {
    await new Promise<void>((r) => queueMicrotask(r))
    await this.flushing
  }
}
