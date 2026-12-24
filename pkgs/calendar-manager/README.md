# calendar-manager

Rust implementation of Deshun's Hermes Calendar Manager automation, live watcher, diagnostics, and isolated test suite.

## Commands

```bash
calendar-manager doctor                         # Live read-only health check across Gmail, Calendar, Beeper, Glimmer, and imsg
calendar-manager e2e --engine glimmer           # Isolated E2E pipeline test (no real writes)
calendar-manager e2e --engine gemini            # Same E2E test orchestrated by Gemini Helium (low) via Hermes
calendar-manager benchmark --engine gemini      # Synthetic acceptance benchmark (Glimmer or Gemini)
calendar-manager verify [--model] [--engine X]  # Verify Hermes local links (and optionally run benchmark)
calendar-manager contacts-status                # Check macOS Contacts authorization status
calendar-manager source-check                   # Verify iMessage chat index and read window
calendar-manager name-check                     # Verify iMessage contact name resolution
calendar-manager permissions [category...]      # Launch Hermes Helper interactive permission prompts
calendar-manager scan [--engine glimmer|gemini] # Daily calendar review scan (writes pending.json, never writes calendar)
calendar-manager live [--parent PID]            # 5-minute coalescing live watcher (supervised by Hermes startup hook)
```

## Build & Install

```bash
cd ~/nix-config/pkgs/calendar-manager
cargo test
cargo build --release
install -m 755 target/release/calendar-manager ~/.local/bin/calendar-manager
```

## Hermes Integration

- `~/.hermes/scripts/*.sh` delegate directly to `~/.local/bin/calendar-manager`.
- `~/.hermes/hooks/calendar-manager/handler.py` is a thin Python shim (required by Hermes's hook loader) supervising `calendar-manager live`.
- `~/.hermes/profiles/calendar/plugins/calendar-review/__init__.py` is a thin Python shim (required by Hermes's plugin loader) delegating card/heading/receipt/markdown rendering to `calendar-manager render`.
- Private state (`beeper-read.json`, `pending.json`, `decision-*`, timestamps, `mail-id`) stays in `~/.hermes/calendar-review/` and is never committed here.

## Fixes vs. Legacy Python Scripts

- **Warning clearing:** Live runs clear stale warnings for sources that just succeeded (instead of permanently unioning old errors in `pending.json`).
- **Actionable errors:** Source and review failures log the actual error reason/category without leaking message bodies or credentials.
- **Step cap:** Increased `review_agent` loop cap from 6 to 8 turns per batch.
- **Dual engine:** Supports both local `glimmer` and `gemini` (`google-ai-ultra` / `gemini-helium` `low` via Hermes) for benchmarks, E2E tests, and scans.
