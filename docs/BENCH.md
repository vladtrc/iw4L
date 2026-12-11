# Benchmark reports

`make bench` records a native Perfetto trace and a manifest. Analysis runs
outside the game through Trace Processor, automatically after the launcher exits.
The terminal report includes frame-time percentiles, FPS, hitches, hot spans,
the ten slowest gameplay frames with their five largest overlapping spans,
load milestones and counters. The final wall interval is excluded because it
ends at trace flush rather than at the next frame boundary. Span overlap is
inclusive and concurrent or nested measurements must not be added.
Benchmarks keep running when unfocused; `IW4L_BENCH=1` also enables load-job observations and a settled
screenshot. `IW4L_PERF=1` records the trace.

```bash
make bench demo0011
make bench ZONE=mp_boneyard
IW4L_BENCH_JOBS=assets make bench demo0011
cargo xtask bench iw4l-artifacts/runs/<uuid>
cargo xtask query <uuid> bench_spans.sql
cargo xtask query <uuid> bench_counters.sql
cargo xtask query <uuid> bench_frames.sql
cargo xtask query <uuid> bench_worst_frames.sql
cargo xtask query <uuid> bench_waterfall.sql
cargo xtask query <uuid> bench_load.sql
cargo xtask query <uuid> bench_jobs.sql
cargo xtask query <uuid> bench_audio.sql
make perf-compare <base> <candidate>
```

Span and counter tables include the complete recording and separate
`*.spawned` windows bounded by the next benchmark mark. They report exact
percentiles from native samples. Missing measurements remain absent.

The frame table intersects each wall interval with the union of the main
schedule and render intervals. `unclassified_ns` is wall minus that union;
concurrent work is counted once. GPU counters describe when results were
delivered; passes overlap and must not be summed.

Load stages and image jobs are raw observations captured before trace flush.
`sole_open_ms` measures when one stage was the only active stage. It does not
predict the time saved by removing that stage. Queue and decode waits stay
separate. Audio fields retain the decoder and process-memory measurements.

Each run keeps `manifest.json` and `trace.pftrace`. The manifest describes the
binary, workload, GPU, window, task pools and caches. Pin the run UUID when
reporting a measurement. `perf-compare` builds each commit and compares
alternating gameplay windows from the approved lifecycle scenario.

## Visual golden gate

Before changing or removing a rendering path, run the play-profile binary on
all three reference maps and record the old path's screenshots once:

```bash
cargo build --profile play -p launcher --locked
cargo xtask visual-golden record --dir iw4l-artifacts/visual-golden
cargo xtask visual-golden verify --dir iw4l-artifacts/visual-golden
```

Verification captures a settled world frame on authority tick 60 with the
animated UI hidden, a fixed material-animation time of one second, and full
mip residency for the reference capture, on
`mp_boneyard`, `mp_overgrown`, and `mp_nightshift` in sequence. It
requires mean local RGB SSIM ≥ 0.99, RGB PSNR ≥ 38 dB, and explicit zero
`PipelineNotReady` and shader-decode errors both at capture and across all
visible-world frames in the run. PNG and binary hashes,
engine logs, and candidate screenshots are retained. The record command
refuses to overwrite an existing baseline; verification never changes it.
Use `--bin` to select a candidate executable. Run on the same GPU, display
resolution, game content and settings for comparable results.

For packed-map and GPU-path comparisons, see [COOKED-PACKS.md](COOKED-PACKS.md).
