import init, { WasmDoc } from './pkg/rustdocs_wasm.js'
import { flatText, localTransactionToOps, REMOTE, remoteOpsToTransaction } from './binding'
import { createEditor } from './editor'
import { OpStore } from './store'
import { Status, Sync } from './sync'

/** Fresh random client id per page load (< 2^53, never 0, which is the server's). */
function newClientId(): number {
  const [hi, lo] = crypto.getRandomValues(new Uint32Array(2))
  return (hi & 0x1fffff) * 2 ** 32 + lo || 1
}

async function main() {
  await init()
  const docName = new URLSearchParams(location.search).get('doc') || 'welcome'
  document.getElementById('doc-name')!.textContent = docName
  const statusEl = document.getElementById('status')!
  let status: Status = 'connecting'

  const crdt = new WasmDoc(newClientId())
  const store = await OpStore.open(docName)
  const stored = await store.load()
  if (stored.length) crdt.apply_remote(JSON.stringify(stored))

  const view = createEditor(document.getElementById('editor')!, crdt.text(), (tr, view) => {
    view.updateState(view.state.apply(tr))
    if (!tr.docChanged || tr.getMeta(REMOTE)) return
    const ops = localTransactionToOps(crdt, tr)
    store.append(ops)
    sync.send(ops)
    if (import.meta.env.DEV && flatText(view.state.doc) !== crdt.text()) {
      console.error('rustdocs: local edit diverged from CRDT')
    }
  })

  const proto = location.protocol === 'https:' ? 'wss' : 'ws'
  const sync = new Sync(
    `${proto}://${location.host}/ws/${encodeURIComponent(docName)}`,
    crdt,
    (opsJson) => {
      store.append(JSON.parse(opsJson))
      const tr = remoteOpsToTransaction(crdt, view.state, opsJson)
      if (tr) view.dispatch(tr)
    },
    (s) => {
      status = s
      statusEl.dataset.state = s
      statusEl.textContent = { connecting: 'Connecting', online: 'Synced', offline: 'Offline, saving locally' }[s]
    },
  )
  sync.connect()
  view.focus()

  // Test and debugging hook.
  Object.assign(window, {
    __rustdocs: {
      text: () => crdt.text(),
      editorText: () => flatText(view.state.doc),
      status: () => status,
      flushed: () => store.flushed(),
    },
  })
}

main()
