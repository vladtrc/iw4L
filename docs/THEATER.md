# Theater

Choose **THEATER** beneath **OPTIONS** on the main menu. The library lists
`iw4l-artifacts/demos/*.iw4ldemo` and `clips/*/clip.iw4ldemo`, newest first.
Tiles show map, duration, type and preview over the IW4 menu background.
Refresh after saving a film. Incompatible, empty or damaged recordings show an error.
Use `record [name]` / `stoprecord` in a match, or `clip` for the recent buffer.
Incompatible recordings require the build that recorded them. Player demos and clips
capture the received world and ordinary/final killcams. Theater initially selects
the killcam viewer; other perspectives share that viewer’s archived world.

Play opens the local film editor. Space pauses; period advances one tick;
comma goes back one tick; Left/Right seek five seconds; Home seeks the start.
Down plays at half speed; Up at double speed. F2 toggles HUD, F3 cycles
perspectives, and F4 toggles controls.
Page Up/Down selects a player. Green timeline ticks mark kills; red ticks mark
deaths for that player. Click the timeline to seek or use event buttons.
Seeks reload the map while retaining edit decisions; decoding runs on a worker.

Controller: D-pad/left stick moves the highlighted item; A selects and B exits.
Start toggles controls, North toggles HUD, West pauses, bumpers select a player,
triggers jump events. Left/Right on the timeline seeks five seconds.
Tab/Shift+Tab and Enter also select controls; Tools/Select opens editing tools.

Free camera uses WASD, Q/E and Shift; hold the right mouse button to look.
K places a camera waypoint; Dolly follows a cubic position path and interpolates
rotation and field of view on the same clock as the recorded scene. Blue timeline
markers and waypoint rows show saved camera times. Waypoints retain their
physical world. Dolly interpolates positions and orientations through a unique
portal between adjacent worlds, including separately placed scene worlds;
ambiguous connections require an explicit camera route. Edit pose jumps to a waypoint
and restores its camera/FOV; Update pose replaces it, Set time moves it to the
playhead, and Delete waypoint removes it. Placing a key at an existing time replaces
that key. FOV controls edit free/chase/attached views; Dolly uses saved waypoint FOVs.
Attach object follows a recorded projectile and holds its last camera when
that object is unavailable. First-person and chase follow the selected player.

Tap R/Record to start/end a segment; hold R/Screenshot for a clean screenshot
and preview. Cuts can be trimmed at the playhead, reordered, deleted and previewed. Highlight reel builds merged windows around the selected
player's recorded kills. Save/Load project uses a sibling `.theater.json` file
and verifies the recording's digest before accepting saved edit decisions.

Export demo saves a cut as a playable recording with simulation timestamps.
Existing exports are preserved. Preview cuts plays edited order through seeks; export is a recording, not an encoded video or an upload.

Recordings/clips receive sibling PNG previews; Theater captures missing previews
when first watched. Films hold the final frame for editing; Play restarts them. Exit returns to the main menu. Back closes the library.

`theater` opens the library; `theater play <name>` opens a film; `help theater`
lists editor commands. Segment indices are zero-based.
`replay` owns file decoding/recording; `theater` owns projects, timeline, browser,
controls and cameras. Sharing, voting, party Theater and CODcast/PIP are not implemented.

## Blender export

From a source checkout, pass the ID printed by the in-game `clip` command:

```sh
extras/blender/export-blender <clip-id>
```

The same command accepts a clip directory or an `.iw4ldemo` file. Keep a portal
recording's sibling `.layout.json` beside it. The exporter supports ordinary
maps, recorded two-map layouts with one portal pair, and recorded shared-space
layouts. Shared-space layouts export one combined world in the recorded coordinate
system.

The output directory `iw4l-artifacts/blender/<clip-id>/` contains an animated,
packed `scene.blend` and `movie.mp4`. Cycles renders the scene, and the exporter
composites the recorded game HUD over it and muxes the original stereo mix.
The command runs the compatible IW4L build on the desktop three times on the
same clock to capture poses/audio and the two HUD backgrounds. Allow the game
window to run until each pass finishes.

Use the same installed game assets as playback (`IW4L_GAMES` or `--games`).
The tool needs Cargo, Blender 5.3, Python 3.11+ with NumPy and Pillow, and
FFmpeg/ffprobe with an H.264 encoder. The defaults are 1280×720, 30 fps and
24 Cycles samples. Use `--output` to choose a new directory or `--help` for
preview quality settings. Failed runs keep their working directory and logs.
