# Game extensions and fork builds

The repository is one Cargo workspace with one lockfile. Every internal
package is inside the checkout. Source builds need no installed games;
running a map requires its referenced games' data.

```sh
cargo build --locked -p launcher                         # all games
cargo build --locked -p launcher --no-default-features   # IW4
cargo build --locked -p launcher --no-default-features --features t5
cargo build --locked -p launcher --no-default-features --features t6
cargo build --locked -p launcher --no-default-features --features iw5
cargo xtask check-workspace --structure-only
```

`extensions/{t5,t6,iw5}` contain the registration facades and family-specific
`fastfile`, `content`, `load` and `gameplay` packages. Each content crate
combines native zone, materials, world, models, animation and audio conversion.
T5 also owns its script adapter. Shared cooking facilities live in `iw_cook`;
extensions depend on the core, not the other way around.

The main runtime packages are `iw_cook`, `iw_sim` and `iw_gpu`;
the workspace retains the existing dependency aliases for consumers.
Core packages cannot depend on family extensions. A family capability
cannot depend on another family's extension or its own registration
facade. `check-workspace` enforces the dependency and checkout boundaries.

For a fork, select only the games needed at the launcher. A new game provides
existing `game_family::GameFamily` contracts through its registration facade;
add its optional dependency and feature to each composition entry point that
should expose it. Generation tools are a separate composition entry point.
