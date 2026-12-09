# Blender Export Pipeline (`extras/blender`)

Offline Blender/Cycles scene export and HUD compositing pipeline for recorded IW4L Theater clips, kept outside the core engine (`crates/`).

## Contents

- `export-blender`: orchestrates fixed-clock pose/HUD capture via `iw4l --features film-capture`, world/material glTF export via `iw4l-gltf-export`, Blender Cycles rendering, and ffmpeg compositing.
- `gltf-export/` (`iw4l-gltf-export` crate): standalone map/scene glTF + material exporter (no GPU/window runtime required).
- `scripts/`: Blender Python helpers (`pose_render.py`, `cycles_device.py`, `film_output.py`, `foliage.py`, `portal_camera.py`, etc.).
- `clip-realism/`: staging and verification notes for realistic gameplay clips.

## Usage

From the repository root:

```bash
# Full Blender scene + composited MP4 export from a Theater clip ID or .iw4ldemo
extras/blender/export-blender <clip-id>

# Standalone map glTF export
cargo run --profile play -p iw4l-gltf-export -- mp_rust
```

See [docs/THEATER.md](../../docs/THEATER.md) for prerequisites (Blender, Python NumPy/Pillow, ffmpeg).
