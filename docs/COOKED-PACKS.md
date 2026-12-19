# Cooked map products and GPU path comparisons

Prepare an immutable map product pack:

```bash
cargo xtask cook-pack mp_boneyard --out iw4l-artifacts/packs/mp_boneyard.iwpack
target/play/iw4l map mp_boneyard
cargo xtask visual-golden verify --packs iw4l-artifacts/packs --require-zero-parse
```

The cook command runs the CPU-only product admission path without a window,
GPU, or screenshot. The independent visual gate runs after publication.
For direct use, run `target/play/iw4l cook-products MAP PATH`
(optionally `--families TOKEN,TOKEN` for an explicit set, or
`--family-overrides TOKEN=0,TOKEN=1` for a local selection policy).

Multiplayer loads use a matching immutable pack from `iw4l-artifacts/packs`
when one is available. Automatic selection prefers a versioned pack for the
current shader settings, such as `mp_boneyard.compiled_ports_v5-uber1.iwpack`.
If no pack matches, the map loads from source.
Pack preparation is an explicit `cook-pack` or `cook-products` command.
Set `IW4L_PACK_DIR` for a different directory or `IW4L_PACK` for a specific
pack. Set `IW4L_PACK_STRICT=1` to require a pack, or
`IW4L_PACK_DISABLE_AUTO=1` to bypass automatic selection.

Negotiated multiplayer requests look for a filename variant keyed by the
exact family set. Local family and environment overrides use their own
canonical variant. Pass the corresponding policy to the explicit cooker.
Map packs include their normalized map and family-policy identity, checked
before activation. Packs lacking that identity must be recooked.

The cooker verifies the full pack directory and every product checksum before
publication. For a standalone check without launching the renderer, run
`target/play/iw4l verify-pack path/to/map.iwpack`. Older packs with the legacy
checksum marker or without the indexed source-revision manifest v2 must be recooked.

The selected pack supplies source file and installation revisions, source directory
listings and resolved search roots captured during cooking. Transport discovery
no longer recalculates cache keys from live file metadata or walks the source
directories on a packed lookup. Manifest v2 maps the sorted fixed-width index
without rebuilding source-inventory maps; individual path results are decoded
only when requested. The configured logical source path layout must
still match the cooked installation.

The runtime validates the directory and each accessed product. Numeric geometry,
texture and PCM rows and compiled WGSL borrow the immutable mapping; 128px
mip tails have separate products so accessing them need not read high mips.
The cooker also records compiled material ABI/source rows. Driver-specific
pipeline objects remain a device responsibility.

The cooker also prepares the map sound catalog and archive index, and bakes
reachable streamed and compressed loaded audio into immutable PCM products.
Linear loaded PCM borrows its bank mapping. Selected packs must contain
exactly one cooked PCM or deterministic rejection outcome for each reachable
non-linear media key before match publication. Older packs without these
products must be recooked; payload integrity is verified on access. The mixer
does not repeat map archive discovery or decode compressed loaded audio from a
selected pack.

The strict verifier requires zero product fallbacks, native FF envelope and
zone reads, IWD archive opens and IWD entry reads. It compares all reference
maps and checks the shader/pipeline health counters.

The cooker prepares immutable static-model and sky geometry products, with
mapped vertex, index and lighting rows and versioned placement metadata.
Selected packs missing these products are rejected and must be recooked.

For ordinary, non-composed map views, retained world and static-model
candidates are independent of camera cell transitions. The camera and both
sun cascades use the combined GPU frustum/LOD cull, with indirect compaction
and conservative temporal Hi-Z for eligible opaque camera rows. Composed
portal views and explicit visibility debugging retain their separate
visibility semantics. The former `IW4L_GPU_*` experimental switches are no
longer used.
