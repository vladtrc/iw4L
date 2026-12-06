# Where to start

This repository is the IW4L runtime. Before writing code or resuming after a
summary, run `git log -3` and `git status`: parallel sessions may commit on master.

Read [md/skills/CONTEXT.md](md/skills/CONTEXT.md), then the skill for the task.
Workflow rules live there by topic; update their owning file when a rule changes.
These instructions describe the maintainer's local workflow. The contribution
interface is [CONTRIBUTING.md](CONTRIBUTING.md).
Runtime documentation starts at [docs/INDEX.md](docs/INDEX.md).

## Build backend (`forge`, experimental)

`Makefile` defaults `CARGO` to [Forge](https://forge.prismsdk.dev/) (`forge` on
`PATH` or `~/.forge/bin/forge`) when installed, falling back to `cargo`. This is
experimental, but verified working on this workspace (`make map` / `play` builds
and live runs). If a build or runtime issue looks compiler-related, override
with `CARGO=cargo` (e.g. `make map mp_rust CARGO=cargo`) to compare against
LLVM.
