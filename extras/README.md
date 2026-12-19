# IW4L Extras (`extras/`)

Optional tools, experiments, and offline pipelines that sit **outside** the core engine (`crates/` and `extensions/`).

## Boundary rules

Enforced by `cargo xtask check-workspace`:

- `crates/*` and `extensions/*` **never** depend on `extras/*`.
- `apps/*` (`bootstrap`, `launcher`) may only depend on `extras/*` behind **off-by-default Cargo features**.
- Core engine builds (`cargo build -p launcher`) compile zero extra brains and zero film-capture hooks.

## Packages

- [`extras/blender/`](blender/README.md) — Blender/Cycles clip export (`export-blender`, Python scripts, `clip-realism/` notes, and the standalone `iw4l-gltf-export` binary). Uses the optional `film-capture` feature on `launcher`.
- [`extras/1v1rustai/`](1v1rustai/README.md) — 1v1 `mp_rust` sniper AI arena (`iw4l-arena-brains` with `kestrel`, `gemini_apex`, `osprey`, `grok`; `arena-video.py`; PerfettoSQL queries; standalone `Makefile`). Uses the optional `arena-brains` feature on `launcher`.
