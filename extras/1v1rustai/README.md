# 1v1 Rust Sniper AI Arena (`extras/1v1rustai`)

Standalone AI duel arena and video pipeline for `mp_rust` 1v1 Intervention matches, kept outside the core engine (`crates/`).

## Contents

- `brains/` (`iw4l-arena-brains` crate): contestant `bots::BotBrain` implementations:
  - `kestrel`
  - `meridian`
  - `gemini_apex`
  - `osprey`
  - `grok`
- `arena-video.py`: simulates one or more headless duels, renders both POVs, and composites a 9:16 dual-FPV MP4 with live scores, player positions on a shared minimap, controller inputs and the final killcam.
- `perfetto/`: PerfettoSQL queries (`arena_bots.sql`, `arena_events.sql`, `arena_notes.sql`).
- `Makefile`: standalone `arena` and `arena-video` targets.

## Usage

Contestant brains are **off by default** in core builds and enabled via the `arena-brains` Cargo feature on `launcher` / `bootstrap`:

```bash
# Headless 1v1 match + PerfettoSQL breakdown
make -f extras/1v1rustai/Makefile arena A=osprey B=grok SCORE=1000 SEED=1

# 9:16 dual-FPV phone video
make -f extras/1v1rustai/Makefile arena-video A=osprey B=meridian SCORE=1000 SEED=1 FPS=30 \
  NAME_A='Osprey · opus55' NAME_B='Meridian · astra63' COLOR_A=E47D5D COLOR_B=34D6C1
```

The video uses `NAME_A` and `NAME_B` on the live HUD and the results panel
after the final killcam. Game commands and filenames use underscores for spaces
and punctuation such as `·`. The in-game name has a 15-byte limit. Longer names
drop underscores if that makes them fit, otherwise they use the first 15 bytes.
Set `COLOR_A` and `COLOR_B` to distinct six-digit RGB values to match each label
to its map marker and controller. The first player appears above the second.
