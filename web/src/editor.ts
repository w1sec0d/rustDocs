import { baseKeymap } from 'prosemirror-commands'
import { history, redo, undo } from 'prosemirror-history'
import { keymap } from 'prosemirror-keymap'
import { Schema } from 'prosemirror-model'
import { EditorState, Transaction } from 'prosemirror-state'
import { EditorView } from 'prosemirror-view'
import { docFromText } from './binding'

// Phase 0 schema: plain paragraphs of text.
export const schema = new Schema({
  nodes: {
    doc: { content: 'paragraph+' },
    paragraph: { content: 'text*', parseDOM: [{ tag: 'p' }], toDOM: () => ['p', 0] },
    text: {},
  },
})

export function createEditor(
  mount: HTMLElement,
  initialText: string,
  onTransaction: (tr: Transaction, view: EditorView) => void,
): EditorView {
  const state = EditorState.create({
    doc: docFromText(schema, initialText),
    plugins: [
      history(),
      keymap({ 'Mod-z': undo, 'Mod-y': redo, 'Shift-Mod-z': redo }),
      keymap(baseKeymap),
    ],
  })
  const view: EditorView = new EditorView(mount, {
    state,
    dispatchTransaction: (tr) => onTransaction(tr, view),
  })
  return view
}
