# RustDocs

Offline-first collaborative document editor. A Rust CRDT engine merges concurrent and offline edits without human approval. The same engine runs on the server and, compiled to WASM, in the browser.

**Status: Phase 0.** Plain-text paragraphs, live sync, offline editing, SQLite and IndexedDB persistence.

## Layout

| Path | What |
|---|---|
| `crates/crdt` | Sequence CRDT (YjsMod/FugueMax integration, tombstones, causal pending queue). No I/O. |
| `crates/wasm` | wasm-bindgen wrapper used by the browser. |
| `crates/server` | axum WebSocket sync hub and SQLite op log; also serves `web/dist`. |
| `web` | Vite + TypeScript + ProseMirror editor, IndexedDB replica, sync client. |
| `e2e` | Playwright end-to-end tests. |

## Run

```sh
pnpm -C web install && pnpm -C web wasm && pnpm -C web build
cargo run -p rustdocs-server          # http://localhost:8080/?doc=demo
```

Environment variables: `PORT` (8080), `RUSTDOCS_DB` (`rustdocs.db`), `RUSTDOCS_STATIC` (`web/dist`).

## Test

```sh
cargo test --workspace                 # engine + server integration tests
pnpm -C e2e install && pnpm -C e2e exec playwright test
```

## Package

```sh
scripts/zip.sh            # writes rustdocs.zip: source only, nothing that .gitignore excludes
scripts/zip.sh out.zip    # custom output path
NO_PNPM=1 scripts/zip.sh  # leave out the bundled pnpm
```

The zip includes a standalone pnpm 12.16.1 for Linux x64, with Node built in, at `tools/pnpm/`. Use it on a minimal machine that has no Node or pnpm:

```sh
unzip rustdocs.zip -d rustdocs && cd rustdocs
tools/pnpm/pnpm -C web install && tools/pnpm/pnpm -C web build
```

Keep `tools/pnpm/dist/` next to the binary. For another platform, set `PNPM_PLATFORM` (`linux-arm64`, `linux-x64-musl` for Alpine, …) and `PNPM_SHA256` (from the GitHub release).

## Sync protocol

JSON over `ws://host/ws/{doc}`:

1. The client sends `hello{version}`.
2. The server replies `welcome{ops it lacks, server version}`.
3. The client sends `ops{everything the server lacks}`: this is how offline edits upload.
4. From then on, both sides stream `ops`.

## Roadmap

1. Engine performance: run-length items, B-tree index, binary encoding, a benchmark for 20k offline ops in under 1s.
2. Rich text: Peritext marks and block types mapped to the ProseMirror schema; remote cursors.
3. Scale: 200-client load generator with injected 50ms RTT, p99 metrics, snapshots/compaction.
4. Undo and conflict UX: selective undo; a merge dialog only when undo overlaps another user's edit.
5. Import/export: `.md` and `.docx`.
6. Hardening: auth, single-binary packaging, presence.
