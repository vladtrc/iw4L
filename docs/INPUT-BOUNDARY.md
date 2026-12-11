# Input ownership boundary

Use `UserCmd` inside `PlayerCommand` and `TickInput` as the authoritative command
boundary. Local devices, remote peers and bots are producers of that boundary.
Producers may choose commands; they may not move players, grant damage or
bypass weapon possession.

Command times and sequences are explicit. Preserve irregular recorded times;
never derive simulation time from render FPS or resample input silently.
Record submitted canonical bytes separately from commands transformed by normal
script constraints. Equal commands alone do not prove equal state.
Presentation controls such as the scoreboard are a separate channel and must
not manufacture movement or weapon commands.

Scene layers: [SCENE-CONTRACT.md](SCENE-CONTRACT.md).
