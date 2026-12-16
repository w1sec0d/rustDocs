import { defineConfig, devices } from '@playwright/test'
import { tmpdir } from 'node:os'
import { join } from 'node:path'

const PORT = 8090
const cargoPath = `${process.env.HOME}/.cargo/bin:${process.env.PATH}`

export default defineConfig({
  testDir: './tests',
  timeout: 30_000,
  use: { baseURL: `http://localhost:${PORT}`, ...devices['Desktop Chrome'] },
  webServer: {
    // Build the WASM engine and the web app, then serve both from the Rust server.
    command: 'pnpm -C web wasm && pnpm -C web build && cargo run -q -p rustdocs-server',
    cwd: '..',
    url: `http://localhost:${PORT}`,
    timeout: 300_000,
    reuseExistingServer: !process.env.CI,
    env: {
      PATH: cargoPath,
      PORT: String(PORT),
      RUSTDOCS_DB: join(tmpdir(), `rustdocs-e2e-${Date.now()}.db`),
      RUSTDOCS_STATIC: 'web/dist',
    },
  },
})
