// Binds a ProseMirror document to the Rust CRDT.
//
// The CRDT holds flat text: paragraphs joined by "\n", positions counted in
// Unicode code points. ProseMirror positions count UTF-16 units plus node
// boundaries; the helpers below translate between the two.

import { Fragment, Node as PMNode, Schema, Slice } from 'prosemirror-model'
import type { EditorState, Transaction } from 'prosemirror-state'
import type { WasmDoc } from './pkg/rustdocs_wasm.js'

export type Op = unknown
type Patch = { t: 'Insert'; pos: number; ch: string } | { t: 'Delete'; pos: number }

export const REMOTE = 'rustdocs-remote'

export function flatText(doc: PMNode): string {
  return doc.textBetween(0, doc.content.size, '\n')
}

const cpLen = (s: string) => Array.from(s).length

/** Code-point offset in the flat text for a ProseMirror position. */
function flatOffset(doc: PMNode, pos: number): number {
  return cpLen(doc.textBetween(0, pos, '\n'))
}

/** ProseMirror position for a code-point offset in the flat text. */
function pmPos(doc: PMNode, offset: number): number {
  let pos = 0
  for (let i = 0; i < doc.childCount; i++) {
    const para = doc.child(i)
    const chars = Array.from(para.textContent)
    if (offset <= chars.length || i === doc.childCount - 1) {
      return pos + 1 + chars.slice(0, offset).join('').length
    }
    offset -= chars.length + 1
    pos += para.nodeSize
  }
  return pos
}

export function docFromText(schema: Schema, text: string): PMNode {
  return schema.node('doc', null, paragraphs(schema, text))
}

function paragraphs(schema: Schema, text: string): PMNode[] {
  return text.split('\n').map((line) => schema.node('paragraph', null, line ? [schema.text(line)] : []))
}

/**
 * Turn a local ProseMirror transaction into CRDT ops. Each step is diffed in
 * flat-text space, anchored at the step's position so that typing "a" next to
 * another "a" lands exactly where the user typed it.
 */
export function localTransactionToOps(crdt: WasmDoc, tr: Transaction): Op[] {
  const ops: Op[] = []
  tr.steps.forEach((step, i) => {
    const before = tr.docs[i]
    const after = i + 1 < tr.docs.length ? tr.docs[i + 1] : tr.doc
    const a = Array.from(flatText(before))
    const b = Array.from(flatText(after))
    const from = (step as unknown as { from?: number }).from
    const hint = from === undefined ? Infinity : flatOffset(before, from)

    let p = 0
    while (p < hint && p < a.length && p < b.length && a[p] === b[p]) p++
    let s = 0
    while (s < a.length - p && s < b.length - p && a[a.length - 1 - s] === b[b.length - 1 - s]) s++

    const del = a.length - p - s
    const ins = b.slice(p, b.length - s).join('')
    if (del > 0) ops.push(...JSON.parse(crdt.delete(p, del)))
    if (ins) ops.push(...JSON.parse(crdt.insert(p, ins)))
  })
  return ops
}

/** Apply remote ops to the CRDT and mirror the visible changes into ProseMirror. */
export function remoteOpsToTransaction(crdt: WasmDoc, state: EditorState, opsJson: string): Transaction | null {
  const patches: Patch[] = JSON.parse(crdt.apply_remote(opsJson))
  if (patches.length === 0) return null
  const schema = state.schema
  const tr = state.tr.setMeta(REMOTE, true).setMeta('addToHistory', false)

  // Coalesce runs (typing bursts, multi-char deletes) into single replace steps.
  let i = 0
  while (i < patches.length) {
    const first = patches[i]
    if (first.t === 'Insert') {
      let text = first.ch
      let j = i + 1
      for (; j < patches.length; j++) {
        const n = patches[j]
        if (n.t !== 'Insert' || n.pos !== first.pos + cpLen(text)) break
        text += n.ch
      }
      const at = pmPos(tr.doc, first.pos)
      tr.replace(at, at, new Slice(Fragment.from(paragraphs(schema, text)), 1, 1))
      i = j
    } else {
      let count = 1
      let j = i + 1
      for (; j < patches.length; j++) {
        const n = patches[j]
        if (n.t !== 'Delete' || n.pos !== first.pos) break
        count++
      }
      tr.delete(pmPos(tr.doc, first.pos), pmPos(tr.doc, first.pos + count))
      i = j
    }
  }

  // Safety net: if the mirror ever drifts, rebuild from the CRDT (source of truth).
  if (flatText(tr.doc) !== crdt.text()) {
    console.warn('rustdocs: editor drifted from CRDT, resetting view')
    tr.replaceWith(0, tr.doc.content.size, paragraphs(schema, crdt.text()))
  }
  return tr
}
