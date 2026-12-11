# 1v1 Rust Sniper AI Arena (`extras/1v1rustai`)

Standalone AI duel arena and video pipeline for `mp_rust` 1v1 Intervention matches, kept outside the core engine (`crates/`).

## Contents

- `brains/` (`iw4l-arena-brains` crate): contestant `bots::BotBrain` implementations:
  - `kestrel`
  - `meridian`
  - `gemini_apex`
  - `osprey`
  - `grok`
- `arena-video.py`: simulates one or more headless duels, renders both POVs, and composites a 9:16 dual-FPV MP4 with live controller overlays and final killcam.
- `perfetto/`: PerfettoSQL queries (`arena_bots.sql`, `arena_events.sql`, `arena_notes.sql`).
- `Makefile`: standalone `arena` and `arena-video` targets.

## Usage

Contestant brains are **off by default** in core builds and enabled via the `arena-brains` Cargo feature on `launcher` / `bootstrap`:

```bash
# Headless 1v1 match + PerfettoSQL breakdown
make -f extras/1v1rustai/Makefile arena A=osprey B=grok SCORE=1000 SEED=1

# 9:16 dual-FPV phone video
make -f extras/1v1rustai/Makefile arena-video A=kestrel B=default SCORE=1000 FPS=30
```
