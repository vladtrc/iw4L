# Cooked map products and GPU path comparisons

Prepare an immutable map product pack:

```bash
cargo xtask cook-pack mp_boneyard --out iw4l-artifacts/packs/mp_boneyard.iwpack
target/play/iw4l map mp_boneyard
cargo xtask visual-golden verify --packs iw4l-artifacts/packs --require-zero-parse
```

Direct map launches select a matching pack from `iw4l-artifacts/packs`.
Set `IW4L_PACK_DIR` for a different directory or `IW4L_PACK` for a specific
pack. Set `IW4L_PACK_STRICT=1` to refuse raw source access. The source-loader
remains available for uncooked workloads.

The cooker verifies the full pack directory and every product checksum before
publication. For a standalone check without launching the renderer, run
`target/play/iw4l verify-pack path/to/map.iwpack`. Older packs with the legacy
checksum marker must be recooked.

The runtime validates the directory and each accessed product. Numeric geometry,
texture and PCM rows and compiled WGSL borrow the immutable mapping; 128px
mip tails have separate products so accessing them need not read high mips.
The cooker also records compiled material ABI/source rows. Driver-specific
pipeline objects remain a device responsibility.

The strict verifier requires zero product fallbacks, native FF envelope and
zone reads, IWD archive opens and IWD entry reads. It compares all reference
maps and checks the shader/pipeline health counters.

Optional GPU-path comparisons:

- `IW4L_GPU_COMPACT=1`: ordered GPU indirect-count compaction.
- `IW4L_GPU_HIZ=1`: conservative mid-frame reverse-Z pyramid.
- `IW4L_GPU_SUN_CULL=1`: indirect static caster culling for both cascades.
- `IW4L_GPU_STATIC_WORLD=1`: cell-keyed static world candidates with GPU
  frustum culling; native model LOD and model visibility remain on the CPU.

Keep experimental paths opt-in until measured against the same workloads.
