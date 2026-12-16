import { expect, Page, test } from '@playwright/test'

const BASE = 'The cat sat. The dog ran.'
const EXPECTED = 'The black cat sat. The dog ran fast.'

declare global {
  interface Window {
    __rustdocs: {
      text(): string
      editorText(): string
      status(): string
      flushed(): Promise<void>
    }
  }
}

const crdtText = (p: Page) => p.evaluate(() => window.__rustdocs?.text())
const status = (p: Page) => p.evaluate(() => window.__rustdocs?.status())
const editor = (p: Page) => p.locator('.ProseMirror')

async function open(page: Page, doc: string) {
  page.on('pageerror', (e) => console.log('[page error]', e.message))
  page.on('console', (m) => m.type() === 'error' && console.log('[console]', m.text()))
  await page.goto(`/?doc=${doc}`)
  await expect.poll(() => status(page)).toBe('online')
}

test('two users edit separate sections of one paragraph offline and converge', async ({ browser }) => {
  const doc = `para-${Date.now()}`
  const ctxA = await browser.newContext()
  const ctxB = await browser.newContext()
  const a = await ctxA.newPage()
  let b = await ctxB.newPage()
  await open(a, doc)
  await open(b, doc)

  // A types the paragraph; B receives it live.
  await editor(a).click()
  await a.keyboard.type(BASE)
  await expect(editor(b)).toHaveText(BASE)

  // Both go offline and edit different sections with real keystrokes.
  await ctxA.setOffline(true)
  await ctxB.setOffline(true)
  await expect.poll(() => status(a)).toBe('offline')
  await expect.poll(() => status(b)).toBe('offline')

  await editor(a).click()
  await a.keyboard.press('Control+Home')
  for (let i = 0; i < 'The '.length; i++) await a.keyboard.press('ArrowRight')
  await a.keyboard.type('black ')

  await editor(b).click()
  await b.keyboard.press('Control+End')
  await b.keyboard.press('ArrowLeft')
  await b.keyboard.type(' fast')

  await expect(editor(a)).toHaveText('The black cat sat. The dog ran.')
  await expect(editor(b)).toHaveText('The cat sat. The dog ran fast.')

  // B closes the tab while still offline: its edit now exists only in IndexedDB.
  await b.evaluate(() => window.__rustdocs.flushed())
  await b.close()

  // B comes back online in a fresh tab (restored from IndexedDB), then A reconnects.
  await ctxB.setOffline(false)
  b = await ctxB.newPage()
  await b.goto(`/?doc=${doc}`)
  await expect(editor(b)).toHaveText('The cat sat. The dog ran fast.') // restored locally
  await ctxA.setOffline(false)

  for (const p of [a, b]) {
    await expect(editor(p)).toHaveText(EXPECTED)
    await expect.poll(() => crdtText(p)).toBe(EXPECTED)
    await expect.poll(() => status(p)).toBe('online')
  }

  // A late joiner gets the merged document from the server (SQLite-backed).
  const c = await (await browser.newContext()).newPage()
  await open(c, doc)
  await expect(editor(c)).toHaveText(EXPECTED)
})

test('live edits in two places sync both ways', async ({ browser }) => {
  const doc = `live-${Date.now()}`
  const a = await (await browser.newContext()).newPage()
  const b = await (await browser.newContext()).newPage()
  await open(a, doc)
  await open(b, doc)

  await editor(a).click()
  await a.keyboard.type('First line')
  await a.keyboard.press('Enter')
  await a.keyboard.type('Second line')
  await expect.poll(() => crdtText(b)).toBe('First line\nSecond line')

  await editor(b).click()
  await b.keyboard.press('Control+End')
  await b.keyboard.type(' from B')
  await a.keyboard.press('Control+Home')
  await a.keyboard.type('A: ')

  const expected = 'A: First line\nSecond line from B'
  await expect.poll(() => crdtText(a)).toBe(expected)
  await expect.poll(() => crdtText(b)).toBe(expected)
  await expect.poll(() => a.evaluate(() => window.__rustdocs.editorText())).toBe(expected)
  await expect.poll(() => b.evaluate(() => window.__rustdocs.editorText())).toBe(expected)
})
