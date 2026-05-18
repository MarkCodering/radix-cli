# Radix

Radix is a local-first Rust agent harness with durable memory, workspace-sandboxed file access, guardrails, a CLI, a local daemon, and a terminal command center.

The project is designed around data ownership: memory, run logs, workspace metadata, and configuration stay on the local machine by default. Ollama is the default AI backend, and there is no cloud fallback unless future configuration explicitly adds one.

## Features

- Local-first CLI: `radix`
- Full-screen TUI command center: `radix tui`
- Local daemon: `radix daemon start`
- Plan-act-reflect agent loop with persisted checkpoints
- Hybrid memory:
  - SQLite index at `~/.radix/memory.sqlite`
  - JSONL event provenance under `~/.radix/events/`
- Workspace sandbox for file access
- Guardrails for sandbox mode, network posture, destructive actions, and file read limits
- Ollama provider with deterministic local fallback when Ollama is offline

## Requirements

- Rust 2021 toolchain
- Optional: Ollama running at `http://localhost:11434`
- Optional for docs: Node.js 20+

## Quick Start

```sh
cargo run -- --help
cargo run -- config show
cargo run -- run "summarize this workspace"
cargo run -- tui
```

Radix stores local data in `~/.radix` by default. For isolated testing, set `RADIX_HOME`:

```sh
RADIX_HOME=/tmp/radix-dev cargo run -- config show
```

## CLI Commands

```sh
radix tui
radix run "<goal>"
radix daemon start
radix memory list
radix memory search "<query>"
radix memory forget <id>
radix workspace add <path>
radix workspace list
radix config show
radix guardrails status
radix guardrails sandbox <read-only|workspace-write|permissive>
radix guardrails enable
radix guardrails disable
```

## Guardrails And Sandbox

Radix guardrails are enabled by default.

Default posture:

- Sandbox mode: `workspace-write`
- Network: local endpoints only
- Write approval required: enabled
- Destructive file actions: blocked until explicit approval support is added
- Max file read size: `1048576` bytes

Sandbox modes:

- `read-only`: file writes are blocked.
- `workspace-write`: reads and writes are limited to configured workspace roots.
- `permissive`: non-destructive access can reach outside workspace roots.

Inspect guardrails:

```sh
cargo run -- guardrails status
```

Change sandbox mode:

```sh
cargo run -- guardrails sandbox read-only
```

## Local Memory

Radix uses SQLite for indexed durable memory and JSONL for inspectable event provenance.

Default paths:

- `~/.radix/config.toml`
- `~/.radix/memory.sqlite`
- `~/.radix/events/*.jsonl`

Memory commands:

```sh
cargo run -- memory list
cargo run -- memory search "local-first"
cargo run -- memory forget <memory-id>
```

## Docs Site

The Astro docs site lives in `docs/`.

```sh
cd docs
npm install
npm run dev
```

Build the docs:

```sh
cd docs
npm run build
```

## Development

Run tests:

```sh
cargo test
```

Run static compilation checks:

```sh
cargo check
```

Format Rust code:

```sh
cargo fmt
```

## Project Layout

```text
src/
  agent.rs       plan-act-reflect agent loop
  config.rs      local config and Radix home paths
  daemon.rs      local HTTP daemon
  guardrails.rs  sandbox and network guardrail decisions
  llm.rs         Ollama and deterministic LLM providers
  memory.rs      SQLite memory and JSONL event log
  policy.rs      workspace policy enforcement
  tools.rs       sandboxed file tools
  tui.rs         ratatui command center
docs/
  Astro documentation site
```
