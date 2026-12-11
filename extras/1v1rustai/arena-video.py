#!/usr/bin/env python3
"""Generate a vertical 9:16 (1080x1920) dual-FPV phone video for an IW4L 1v1 bot match.

Pipeline:
  1. Run a fast headless `serve` match between two registered BotBrain IDs,
     recording both the `.iw4ldemo` (through final killcam) and per-tick bot inputs.
  2. Render two deterministic FPV videos from that single demo (Bot A POV and Bot B POV).
  3. Composite both FPVs with scores, a live minimap and animated controllers
     into a vertical 1080x1920 MP4 via Pillow + ffmpeg.

Usage:
  python3 extras/1v1rustai/arena-video.py kestrel default
  python3 extras/1v1rustai/arena-video.py kestrel default --name-a codex-kestrel --name-b default --score 1000 --fps 30
"""

from __future__ import annotations

import argparse
import json
import math
import os
import re
import subprocess
import sys
import tempfile
import time
from concurrent.futures import ThreadPoolExecutor
from dataclasses import dataclass
from functools import lru_cache
from pathlib import Path
from typing import Dict, List, Optional, Tuple

from PIL import Image, ImageDraw, ImageFilter, ImageFont

# IW4L UserCmd::buttons bitmasks (crates/playerstate_iw4/src/usercmd.rs)
BTN_ATTACK = 0x1
BTN_SPRINT = 1 << 1
BTN_MELEE = 0x4
BTN_USE = 0x8
BTN_RELOAD = 0x10
BTN_USE_RELOAD = 0x20
BTN_PRONE = 0x100
BTN_CROUCH = 0x200
BTN_JUMP = 0x400
BTN_ADS = 0x800
BTN_BREATH = 0x2000
BTN_FRAG = 0x4000
BTN_SMOKE = 0x8000

OUT_W = 1080
OUT_H = 1920
HALF_H = OUT_H // 2  # 960
SIM_HZ = 20

ACCENT_A = (56, 189, 248)
ACCENT_B = (249, 115, 22)


@dataclass
class TickInput:
    tick: int
    ms: int
    btn: int
    fwd: int
    right: int
    pitch: float
    yaw: float
    weap: int
    ads: float
    hp: int
    kills: int
    deaths: int
    score: int
    pos: tuple[float, float] | None = None


def find_font(bold: bool = True, mono: bool = False) -> Optional[str]:
    if mono:
        candidates = (
            [
                "/usr/share/fonts/openmono/OpenMono-Bold.ttf",
                "/usr/share/fonts/adwaita-mono-fonts/AdwaitaMono-Bold.ttf",
                "/usr/share/fonts/liberation-mono-fonts/LiberationMono-Bold.ttf",
                "/usr/share/fonts/truetype/dejavu/DejaVuSansMono-Bold.ttf",
                "/usr/share/fonts/TTF/DejaVuSansMono-Bold.ttf",
            ]
            if bold
            else [
                "/usr/share/fonts/openmono/OpenMono-Regular.ttf",
                "/usr/share/fonts/adwaita-mono-fonts/AdwaitaMono-Regular.ttf",
                "/usr/share/fonts/liberation-mono-fonts/LiberationMono-Regular.ttf",
            ]
        )
    else:
        candidates = (
            [
                "/usr/share/fonts/urw-base35/NimbusSans-Bold.otf",
                "/usr/share/fonts/truetype/liberation2/LiberationSans-Bold.ttf",
                "/usr/share/fonts/julietaula-montserrat-fonts/Montserrat-Bold.otf",
                "/usr/share/fonts/google-carlito-fonts/Carlito-Bold.ttf",
                "/usr/share/fonts/google-droid-sans-fonts/DroidSans-Bold.ttf",
                "/usr/share/fonts/truetype/dejavu/DejaVuSans-Bold.ttf",
                "/usr/share/fonts/TTF/DejaVuSans-Bold.ttf",
                "/usr/share/fonts/adwaita-mono-fonts/AdwaitaMono-Bold.ttf",
            ]
            if bold
            else [
                "/usr/share/fonts/adwaita-sans-fonts/AdwaitaSans-Regular.ttf",
                "/usr/share/fonts/google-droid-sans-fonts/DroidSans.ttf",
                "/usr/share/fonts/truetype/dejavu/DejaVuSans.ttf",
                "/usr/share/fonts/TTF/DejaVuSans.ttf",
            ]
        )
    for path in candidates:
        if os.path.exists(path):
            return path
    return None


def load_font(
    size: int, bold: bool = True, mono: bool = False
) -> ImageFont.FreeTypeFont | ImageFont.ImageFont:
    path = find_font(bold=bold, mono=mono)
    if path:
        return ImageFont.truetype(path, size)
    try:
        return ImageFont.load_default(size=size)
    except TypeError:
        return ImageFont.load_default()


def load_dotenv(root: Path) -> Dict[str, str]:
    env = dict(os.environ)
    dotenv = root / ".env"
    if dotenv.exists():
        for raw in dotenv.read_text().splitlines():
            line = raw.strip()
            if not line or line.startswith("#") or "=" not in line:
                continue
            k, v = line.split("=", 1)
            k = k.strip()
            v = v.strip().strip('"').strip("'")
            if k and k not in env:
                env[k] = v
    return env


def angle_delta_deg(curr: float, prev: float) -> float:
    d = curr - prev
    while d > 180.0:
        d -= 360.0
    while d < -180.0:
        d += 360.0
    return d


HUD_H = 360
VIEW_H = (OUT_H - HUD_H) // 2
MAP_SIZE = HUD_H
PAD_W, PAD_H = 320, 176
INK = (17, 17, 16)
WHITE = (241, 240, 232)
RULE = (73, 73, 69)
BUTTONS = {
    "LT": BTN_ADS,
    "RT": BTN_ATTACK,
    "LB": BTN_SMOKE,
    "RB": BTN_FRAG,
    "X": BTN_RELOAD | BTN_USE_RELOAD | BTN_USE,
    "Y": 0,
    "A": BTN_JUMP,
    "B": BTN_CROUCH | BTN_PRONE,
    "LS": BTN_SPRINT | BTN_BREATH,
    "RS": BTN_MELEE,
}


def mix(a, b, amount):
    return tuple(round(x + (y - x) * amount) for x, y in zip(a, b, strict=True))


def parse_accent(value: str):
    if not re.fullmatch(r"#?[0-9a-fA-F]{6}", value):
        raise argparse.ArgumentTypeError("expected a six-digit RGB color")
    return tuple(bytes.fromhex(value.lstrip("#")))


def _centered_text(draw, cx, cy, text, font, fill):
    left, top, right, bottom = draw.textbbox((0, 0), text, font=font)
    draw.text((cx - (left + right) / 2, cy - (top + bottom) / 2), text, font=font, fill=fill)


class Player:
    def __init__(self, name, accent):
        self.name = name
        self.accent = accent
        self.last = None
        self.live = False
        self.move = self.look = (0, 0)
        self.age = dict.fromkeys((*BUTTONS, "move", "look"), math.inf)

    def update(self, inp: TickInput | None, dt: float) -> None:
        previous = self.last if self.live else None
        self.live = inp is not None
        self.move = self.look = (0, 0)
        switched = False
        pressed = 0
        if inp:
            self.move = inp.right / 127, -inp.fwd / 127
            pressed = inp.btn
            if previous:
                self.look = (-angle_delta_deg(inp.yaw, previous.yaw) / 18, (inp.pitch - previous.pitch) / 12)
                switched = inp.weap != previous.weap
            self.last = inp
        for key, mask in BUTTONS.items():
            down = switched if key == "Y" else pressed & mask
            self.age[key] = 0.0 if down else self.age[key] + dt

        # Ignore drift below half a pixel of stick travel.
        for key, vector in (("move", self.move), ("look", self.look)):
            self.age[key] = 0.0 if math.hypot(*vector) >= 0.05 else self.age[key] + dt

    def light(self, key: str) -> float:
        hold, fade = (0.05, 0.25) if key in ("move", "look") else (0.15, 0.45)
        t = min(1.0, max(0.0, (self.age[key] - hold) / fade))
        return 1 - t * t * (3 - 2 * t)


def shell_path():
    side = [(160, 46), (75, 46)]
    for p1, p2, p3 in [
        ((43, 46), (30, 65), (20, 118)),
        ((11, 164), (39, 177), (67, 149)),
        ((83, 133), (88, 130), (105, 130)),
    ]:
        p0 = side[-1]
        for i in range(1, 21):
            t = i / 20
            u = 1 - t
            side.append(
                tuple(
                    u**3 * a + 3 * u * u * t * b + 3 * u * t * t * c + t**3 * d
                    for a, b, c, d in zip(p0, p1, p2, p3, strict=True)
                )
            )
    side.append((160, 130))
    return side + [(PAD_W - x, y) for x, y in reversed(side)]


@lru_cache(maxsize=1)
def controller_base():
    # Draw at double resolution so the silhouettes and stick travel stay smooth.
    pad = Image.new("RGBA", (PAD_W * 2, PAD_H * 2))
    d = ImageDraw.Draw(pad)
    d.polygon([(round(2 * x), round(2 * y)) for x, y in shell_path()], fill=WHITE)
    d.rectangle((217, 180, 239, 248), fill=INK)
    d.rectangle((194, 203, 262, 225), fill=INK)
    return pad


@lru_cache(maxsize=2)
def pad_font(size):
    return load_font(size)


def draw_controller(player: Player) -> Image.Image:
    pad = controller_base().copy()
    d = ImageDraw.Draw(pad)
    d.rectangle((305, 110, 335, 140), fill=player.accent)
    for key, x, y in (
        ("LT", 75, 30),
        ("LB", 119, 30),
        ("RB", 201, 30),
        ("RT", 245, 30),
        ("X", 221, 88),
        ("Y", 244, 65),
        ("A", 244, 111),
        ("B", 267, 88),
    ):
        light = player.light(key)
        face = len(key) == 1
        fill = mix(INK if face else RULE, player.accent, light)
        cx, cy = 2 * x, 2 * y
        if face:
            d.ellipse((cx - 29, cy - 29, cx + 29, cy + 29), fill=fill)
        else:
            d.rectangle((cx - 40, cy - 23, cx + 40, cy + 23), fill=fill)
        label = INK if 0.299 * fill[0] + 0.587 * fill[1] + 0.114 * fill[2] > 140 else WHITE
        _centered_text(d, cx, cy, key, pad_font(36 if face else 30), label)

    # The moving cap indicates deflection. A separate ring shows a stick click.
    for key, x, y, (dx, dy), motion in (
        ("LS", 69, 84, player.move, player.light("move")),
        ("RS", 177, 101, player.look, player.light("look")),
    ):
        mag = max(1, math.hypot(dx, dy))
        cx = round(2 * x + 20 * dx / mag)
        cy = round(2 * y + 20 * dy / mag)
        click = player.light(key)
        d.ellipse(
            (2 * x - 49, 2 * y - 49, 2 * x + 49, 2 * y + 49),
            fill=INK,
            outline=mix(INK, player.accent, click),
            width=7,
        )
        radius = 24 - round(6 * click)
        d.ellipse(
            (cx - radius, cy - radius, cx + radius, cy + radius),
            fill=mix(WHITE, player.accent, max(motion, click)),
        )
    return pad.resize((PAD_W, PAD_H), Image.Resampling.LANCZOS)


class Minimap:
    def __init__(self, nodes, grid, positions):
        xs, ys, zs = zip(*nodes, strict=True)
        xs, ys = list(xs), list(ys)
        for x, y in positions:
            xs.append(x)
            ys.append(y)
        self.cx = (max(xs) + min(xs)) / 2
        self.cy = (max(ys) + min(ys)) / 2
        span = max(max(xs) - min(xs), max(ys) - min(ys))
        self.scale = (MAP_SIZE - 56) / max(span, grid)
        size = 2 * MAP_SIZE
        terrain = Image.new("L", (size, size))
        d = ImageDraw.Draw(terrain)
        floor = sorted(zs)[len(zs) // 2]
        r = max(1, round(grid * self.scale))
        for x, y, z in sorted(nodes, key=lambda node: node[2]):
            u, v = self.project(x, y)
            shade = 142 if z - floor > grid else 87
            d.rectangle((u - r, v - r, u + r, v + r), fill=shade)
        # Suppress small gaps between cells, keeping two distinct floor heights.
        terrain = terrain.filter(ImageFilter.GaussianBlur(3))
        self.base = terrain.point(lambda v: 30 if v < 47 else 89 if v < 112 else 139).convert("RGB")

    def project(self, x, y):
        return (
            round(MAP_SIZE + 2 * (x - self.cx) * self.scale),
            round(MAP_SIZE - 2 * (y - self.cy) * self.scale),
        )

    def draw(self, players):
        img = self.base.copy()
        d = ImageDraw.Draw(img)
        points = [(p, *self.project(*p.last.pos)) for p in players if p.last and p.last.pos]
        if len(points) == 2:
            (a, x, y), (b, u, v) = points
            distance = math.hypot(u - x, v - y)
            if distance < 54:
                angle = math.atan2(v - y, u - x)
                dx, dy = 27 * math.cos(angle), 27 * math.sin(angle)
                mx, my = (x + u) / 2, (y + v) / 2
                points = [(a, mx - dx, my - dy), (b, mx + dx, my + dy)]
        for p, x, y in points:
            if p.live:
                angle = -math.radians(p.last.yaw)
                arrow = [
                    (x + r * math.cos(angle + t), y + r * math.sin(angle + t))
                    for r, t in [(49, 0), (27, -0.47), (27, 0.47)]
                ]
                d.polygon(arrow, fill=p.accent, outline=INK, width=3)
        for p, x, y in points:
            d.ellipse((x - 26, y - 26, x + 26, y + 26), fill=INK)
            d.ellipse(
                (x - 21, y - 21, x + 21, y + 21),
                fill=p.accent if p.live else INK,
                outline=None if p.live else p.accent,
                width=7,
            )
        return img.resize((MAP_SIZE, MAP_SIZE), Image.Resampling.LANCZOS)


@lru_cache(maxsize=8)
def score_panel(name, score, accent):
    panel = Image.new("RGB", (360, HUD_H // 2), INK)
    d = ImageDraw.Draw(panel)
    d.rectangle((32, 23, 54, 45), fill=accent)
    for text, x, y, size in [(name, 68, 23, 30), (str(score), 32, 63, 130)]:
        font = load_font(size)
        width = font.getlength(text)
        if width > 336 - x:
            font = load_font(max(16, int(size * (336 - x) / width)))
            if font.getlength(text) > 336 - x:
                while text and font.getlength(text + "…") > 336 - x:
                    text = text[:-1]
                text += "…"
        left, top, _, _ = font.getbbox(text)
        d.text((x - left, y - top), text, font=font, fill=WHITE)
    return panel


def draw_center_hud(canvas, players, minimap):
    d = ImageDraw.Draw(canvas)
    d.rectangle((0, VIEW_H, OUT_W, VIEW_H + HUD_H - 1), fill=INK)
    for i, player in enumerate(players):
        top = VIEW_H + i * (HUD_H // 2)
        score = player.last.score if player.last else 0
        canvas.paste(score_panel(player.name, score, player.accent), (0, top))
        canvas.alpha_composite(draw_controller(player), (OUT_W - PAD_W - 20, top + 2))
    d.line((0, HALF_H, OUT_W, HALF_H), fill=RULE, width=2)
    if minimap:
        canvas.paste(minimap.draw(players), ((OUT_W - MAP_SIZE) // 2, HALF_H - MAP_SIZE // 2))


def draw_result(players):
    card = Image.new("RGBA", (OUT_W, OUT_H), (0, 0, 0, 95))
    d = ImageDraw.Draw(card)
    d.rectangle((0, HALF_H - 320, OUT_W, HALF_H + 320), fill=INK)
    for x, label, anchor in [(64, "1V1   /   FINAL", "lm"), (780, "KILLS", "rm"), (1016, "SCORE", "rm")]:
        d.text((x, 727), label, font=load_font(32), fill=WHITE, anchor=anchor)
    for i, player in enumerate(sorted(players, key=lambda p: p.last.score, reverse=True)):
        y = 906 + 216 * i
        d.line((64, y - 108, 1016, y - 108), fill=RULE, width=2)
        d.rectangle((64, y - 45, 80, y + 45), fill=player.accent)
        font = load_font(52)
        if font.getlength(player.name) > 510:
            font = load_font(max(1, int(52 * 510 / font.getlength(player.name))))
        d.text((112, y), player.name, font=font, fill=WHITE, anchor="lm")
        d.text((780, y), str(player.last.kills), font=load_font(100), fill=player.accent, anchor="rm")
        d.text((1016, y), str(player.last.score), font=load_font(64), fill=WHITE, anchor="rm")
    return card


def draw_ff_badge(canvas: Image.Image, speed: float, font: ImageFont.ImageFont) -> None:
    d = ImageDraw.Draw(canvas)
    label = f">> {speed:g}x"
    half_width = int(font.getlength(label) / 2) + 18
    d.rectangle((OUT_W // 2 - half_width, 28, OUT_W // 2 + half_width, 80), fill=INK)
    _centered_text(d, OUT_W // 2, 54, label, font, WHITE)


def extract_kill_times(
    inputs_by_client: Dict[int, Dict[int, TickInput]],
    id_a: int,
    id_b: int,
    first_tick: int,
    max_sec: Optional[float],
) -> List[float]:
    """Return sorted video timestamps (seconds from first_tick) where a kill occurred."""
    map_a = inputs_by_client.get(id_a, {})
    map_b = inputs_by_client.get(id_b, {})
    all_ticks = sorted(set(map_a.keys()) | set(map_b.keys()))
    kill_times: List[float] = []
    prev_ka = 0
    prev_kb = 0
    for tick in all_ticks:
        if tick < first_tick:
            continue
        ka = map_a[tick].kills if tick in map_a else prev_ka
        kb = map_b[tick].kills if tick in map_b else prev_kb
        if ka + kb > prev_ka + prev_kb:
            sec = (tick - first_tick) / float(SIM_HZ)
            if max_sec is None or sec < max_sec:
                kill_times.append(sec)
        prev_ka = max(prev_ka, ka)
        prev_kb = max(prev_kb, kb)
    return kill_times


def compute_speed_segments(
    duration: float,
    kill_times: List[float],
    fk_start_sec: Optional[float],
    idle_threshold: float,
    idle_speed: float,
    idle_pre_kill: float,
    idle_post_kill: float,
) -> Tuple[List[Tuple[float, float]], List[Tuple[float, float, float]]]:
    """Return (ff_intervals, segments) where segments cover [0, duration] as (start, end, speed)."""
    if idle_threshold <= 0 or idle_speed <= 1.0 or duration <= 0:
        return [], [(0.0, duration, 1.0)]

    end_limit = fk_start_sec if fk_start_sec is not None else duration
    gaps: List[Tuple[float, float]] = []
    if kill_times:
        gaps.append((0.0, kill_times[0]))
        for i in range(len(kill_times) - 1):
            gaps.append((kill_times[i], kill_times[i + 1]))
        if fk_start_sec is None:
            gaps.append((kill_times[-1], end_limit))
    else:
        gaps.append((0.0, end_limit))

    ff_intervals: List[Tuple[float, float]] = []
    for g_start, g_end in gaps:
        if g_end - g_start < idle_threshold:
            continue
        s = max(0.0, g_start + idle_post_kill)
        e = min(end_limit, g_end - idle_pre_kill)
        if e - s >= 1.0:
            ff_intervals.append((s, e))

    if not ff_intervals:
        return [], [(0.0, duration, 1.0)]

    segments: List[Tuple[float, float, float]] = []
    cursor = 0.0
    for s, e in ff_intervals:
        if s > cursor + 1e-3:
            segments.append((cursor, s, 1.0))
        segments.append((s, e, idle_speed))
        cursor = e
    if duration > cursor + 1e-3:
        segments.append((cursor, duration, 1.0))
    return ff_intervals, segments


def build_piecewise_setpts_expr(segments: List[Tuple[float, float, float]]) -> str:
    """Build an ffmpeg setpts expression mapping source time T -> sped-up output time."""
    out_offsets: List[float] = []
    acc = 0.0
    for s, e, spd in segments:
        out_offsets.append(acc)
        acc += (e - s) / spd

    last_s, _, last_spd = segments[-1]
    last_out = out_offsets[-1]
    expr = f"{last_out:.4f}+(T-{last_s:.4f})/{last_spd:.4f}"
    for i in range(len(segments) - 2, -1, -1):
        s, e, spd = segments[i]
        out_off = out_offsets[i]
        piece = f"{out_off:.4f}+(T-{s:.4f})/{spd:.4f}"
        expr = f"if(lt(T,{e:.4f}),{piece},{expr})"
    return f"({expr})/TB"


def atempo_chain(speed: float) -> str:
    """Return chained atempo filters (safe for any speed > 0)."""
    parts: List[str] = []
    rem = speed
    while rem > 2.0 + 1e-6:
        parts.append("atempo=2.0")
        rem /= 2.0
    while rem < 0.5 - 1e-6:
        parts.append("atempo=0.5")
        rem /= 0.5
    parts.append(f"atempo={rem:.4f}")
    return ",".join(parts)


def probe_duration_secs(mp4: Path) -> float:
    out = subprocess.check_output(
        [
            "ffprobe",
            "-v",
            "error",
            "-show_entries",
            "format=duration",
            "-of",
            "default=noprint_wrappers=1:nokey=1",
            str(mp4),
        ],
        text=True,
    ).strip()
    return float(out)


def pick_video_encoder() -> List[str]:
    listed = subprocess.check_output(
        ["ffmpeg", "-hide_banner", "-encoders"],
        stderr=subprocess.DEVNULL,
        text=True,
    )
    encoders = {
        parts[1]
        for line in listed.splitlines()
        if len(parts := line.split()) >= 2
    }
    if "h264_nvenc" in encoders:
        probe = subprocess.run(
            [
                "ffmpeg",
                "-hide_banner",
                "-loglevel",
                "error",
                "-f",
                "lavfi",
                "-i",
                f"color=c=black:s={OUT_W}x{OUT_H}:d=0.05",
                "-c:v",
                "h264_nvenc",
                "-f",
                "null",
                "-",
            ],
            stdout=subprocess.DEVNULL,
            stderr=subprocess.DEVNULL,
        )
        if probe.returncode == 0:
            return [
                "-c:v",
                "h264_nvenc",
                "-preset",
                "p5",
                "-rc",
                "vbr",
                "-cq",
                "23",
                "-b:v",
                "8M",
                "-maxrate",
                "10M",
                "-bufsize",
                "16M",
            ]
    if "libx264" in encoders:
        return ["-c:v", "libx264", "-preset", "fast", "-crf", "21", "-maxrate", "10M", "-bufsize", "16M"]
    if "libopenh264" in encoders:
        return ["-c:v", "libopenh264", "-b:v", "8M"]
    if "mpeg4" in encoders:
        return ["-c:v", "mpeg4", "-q:v", "4"]
    raise RuntimeError("ffmpeg has no H.264 or MPEG-4 video encoder")


def has_audio_stream(mp4: Path) -> bool:
    out = subprocess.check_output(
        [
            "ffprobe",
            "-v",
            "error",
            "-select_streams",
            "a",
            "-show_entries",
            "stream=index",
            "-of",
            "csv=p=0",
            str(mp4),
        ],
        text=True,
    ).strip()
    return bool(out)


def run_step(
    cmd: List[str],
    env: Dict[str, str],
    cwd: Path,
    label: str,
    prefix: str = "",
) -> str:
    if not prefix:
        print(f"\n==> {label}")
        print("    " + " ".join(cmd))
    t0 = time.monotonic()
    proc = subprocess.Popen(
        cmd,
        cwd=str(cwd),
        env=env,
        stdout=subprocess.PIPE,
        stderr=subprocess.STDOUT,
        text=True,
        bufsize=1,
    )
    lines: List[str] = []
    assert proc.stdout is not None
    tag = f"[{prefix}] " if prefix else ""
    for line in proc.stdout:
        lines.append(line)
        if any(
            tok in line
            for tok in (
                "ARENA_STATS",
                "ARENA_RECORD_",
                "ARENA_FINAL_KILLCAM_",
                "record:",
                "stoprecord:",
                "render:",
                "bots: add",
                "exitLevel",
                "match ended",
                "error",
                "ERROR",
            )
        ):
            print(f"    {tag}{line.rstrip()}", flush=True)
    rc = proc.wait()
    dt = time.monotonic() - t0
    if rc != 0:
        tail = "".join(lines[-40:])
        raise RuntimeError(f"{label} failed (exit {rc}) after {dt:.1f}s:\n{tail}")
    print(f"    {tag}done in {dt:.1f}s", flush=True)
    return "".join(lines)


def load_input_log(path: Path) -> tuple[dict[int, dict[int, TickInput]], Minimap | None]:
    by_client: Dict[int, Dict[int, TickInput]] = {}
    nodes, grid = [], 0
    with path.open() as f:
        for line in f:
            line = line.strip()
            if not line:
                continue
            row = json.loads(line)
            if "nodes" in row:
                nodes, grid = row["nodes"], row["grid"]
                continue
            cid = int(row["id"])
            t = int(row["tick"])
            by_client.setdefault(cid, {})[t] = TickInput(
                tick=t,
                ms=int(row["ms"]),
                btn=int(row["btn"]),
                fwd=int(row["fwd"]),
                right=int(row["right"]),
                pitch=float(row["pitch"]),
                yaw=float(row["yaw"]),
                weap=int(row["weap"]),
                ads=float(row["ads"]),
                hp=int(row["hp"]),
                kills=int(row["k"]),
                deaths=int(row["d"]),
                score=int(row["score"]),
                pos=(row["x"], row["y"]) if "x" in row and "y" in row else None,
            )
    positions = (i.pos for ticks in by_client.values() for i in ticks.values() if i.pos)
    return by_client, Minimap(nodes, grid, positions) if nodes else None


def composite_vertical_video(
    pov_a: Path,
    pov_b: Path,
    inputs_by_client: Dict[int, Dict[int, TickInput]],
    id_a: int,
    id_b: int,
    name_a: str,
    name_b: str,
    first_tick: int,
    fk_start: Optional[int],
    fk_end: Optional[int],
    output: Path,
    fps: int,
    minimap: Minimap | None,
    accent_a: tuple[int, int, int],
    accent_b: tuple[int, int, int],
    idle_threshold: float = 20.0,
    idle_speed: float = 3.0,
    idle_pre_kill: float = 4.0,
    idle_post_kill: float = 2.0,
) -> None:
    dur_a = probe_duration_secs(pov_a)
    dur_b = probe_duration_secs(pov_b)
    duration = min(dur_a, dur_b)
    total_overlay_frames = max(1, int(math.ceil(duration * SIM_HZ)) + 2)

    audio_a = has_audio_stream(pov_a)
    audio_b = has_audio_stream(pov_b)

    fk_start_sec: Optional[float] = None
    if fk_start is not None:
        fk_start_sec = max(0.0, (fk_start - first_tick) / float(SIM_HZ))

    kill_times = extract_kill_times(inputs_by_client, id_a, id_b, first_tick, fk_start_sec)
    ff_intervals, speed_segments = compute_speed_segments(
        duration=duration,
        kill_times=kill_times,
        fk_start_sec=fk_start_sec,
        idle_threshold=idle_threshold,
        idle_speed=idle_speed,
        idle_pre_kill=idle_pre_kill,
        idle_post_kill=idle_post_kill,
    )

    filter_parts = []
    top = "0:v"
    if fk_start_sec is not None:
        filter_parts.append("[0:v]split=3[a_top][a_fk_bg][a_fk_fg]")
        top = "a_top"
    view = f"scale=-2:{VIEW_H}:flags=lanczos,crop={OUT_W}:{VIEW_H},setsar=1"
    filter_parts.extend([
        f"[{top}]{view},pad={OUT_W}:{VIEW_H + HUD_H}:0:0[top]",
        f"[1:v]{view}[bot]",
        "[top][bot]vstack=inputs=2[stacked]",
    ])
    if fk_start_sec is not None:
        filter_parts.extend([
            f"[a_fk_bg]scale=-2:{OUT_H}:flags=bilinear,crop={OUT_W}:{OUT_H}:(iw-{OUT_W})/2:0,boxblur=28:2,eq=brightness=-0.18,setsar=1[fk_bg]",
            f"[a_fk_fg]scale={OUT_W}:-2:flags=lanczos,setsar=1[fk_fg]",
            "[fk_bg][fk_fg]overlay=(W-w)/2:(H-h)/2[fk_full]",
            f"[stacked][fk_full]overlay=0:0:enable='gte(t,{fk_start_sec:.3f})'[views]",
        ])
    else:
        filter_parts.append("[stacked]null[views]")
    filter_parts.append("[views][2:v]overlay=0:0:shortest=1:eof_action=pass[vbase]")

    audio_src = "0:a" if audio_a else ("1:a" if audio_b else None)
    map_audio: List[str] = []
    if ff_intervals:
        setpts_expr = build_piecewise_setpts_expr(speed_segments)
        filter_parts.append(f"[vbase]setpts='{setpts_expr}'[vout]")
        if audio_src is not None:
            k = len(speed_segments)
            split_labels = "".join(f"[asrc{j}]" for j in range(k))
            filter_parts.append(f"[{audio_src}]asplit={k}{split_labels}")
            seg_labels = []
            for j, (s, e, spd) in enumerate(speed_segments):
                chain = f"[asrc{j}]atrim=start={s:.4f}:end={e:.4f},asetpts=PTS-STARTPTS"
                if spd != 1.0:
                    chain += f",{atempo_chain(spd)}"
                chain += f"[aseg{j}]"
                filter_parts.append(chain)
                seg_labels.append(f"[aseg{j}]")
            filter_parts.append(f"{''.join(seg_labels)}concat=n={k}:v=0:a=1[aout]")
            map_audio = ["-map", "[aout]", "-c:a", "aac", "-b:a", "192k"]
    else:
        filter_parts.append("[vbase]null[vout]")
        if audio_src is not None:
            map_audio = ["-map", audio_src, "-c:a", "aac", "-b:a", "192k"]

    output.parent.mkdir(parents=True, exist_ok=True)
    vcodec_args = pick_video_encoder()
    ffmpeg_cmd = [
        "ffmpeg",
        "-y",
        "-hide_banner",
        "-loglevel",
        "error",
        "-i",
        str(pov_a),
        "-i",
        str(pov_b),
        "-f",
        "rawvideo",
        "-pix_fmt",
        "rgba",
        "-s",
        f"{OUT_W}x{OUT_H}",
        "-r",
        str(SIM_HZ),
        "-i",
        "-",
        "-filter_complex",
        ";".join(filter_parts),
        "-map",
        "[vout]",
        *map_audio,
        "-r",
        str(fps),
        *vcodec_args,
        "-pix_fmt",
        "yuv420p",
        "-movflags",
        "+faststart",
        str(output),
    ]

    if ff_intervals:
        ff_src_secs = sum(e - s for s, e in ff_intervals)
        saved_secs = ff_src_secs * (1.0 - 1.0 / idle_speed)
        out_dur = duration - saved_secs
        print(
            f"\n==> Compositing {OUT_W}x{OUT_H} @ {fps}fps ({duration:.1f}s -> {out_dur:.1f}s, "
            f"{len(ff_intervals)} idle gaps @ {idle_speed:g}x saving {saved_secs:.1f}s, "
            f"{total_overlay_frames} HUD ticks) -> {output}"
        )
    else:
        print(f"\n==> Compositing {OUT_W}x{OUT_H} @ {fps}fps ({duration:.1f}s, {total_overlay_frames} HUD ticks) -> {output}")
    t0 = time.monotonic()
    proc = subprocess.Popen(ffmpeg_cmd, stdin=subprocess.PIPE)
    assert proc.stdin is not None

    font_ff = load_font(32, bold=True, mono=True)
    players = (Player(name_a, accent_a), Player(name_b, accent_b))
    logs = (inputs_by_client.get(id_a, {}), inputs_by_client.get(id_b, {}))
    result_card = None
    dt = 1 / SIM_HZ
    try:
        for i in range(total_overlay_frames):
            sim_tick = first_tick + i
            canvas = Image.new("RGBA", (OUT_W, OUT_H))
            if fk_start is None or sim_tick < fk_start:
                for player, log in zip(players, logs, strict=True):
                    player.update(log.get(sim_tick), dt)
                draw_center_hud(canvas, players, minimap)
                fast = any(s <= i / SIM_HZ < e for s, e in ff_intervals)
                dt = 1 / (SIM_HZ * (idle_speed if fast else 1))
                if fast:
                    draw_ff_badge(canvas, idle_speed, font_ff)
            elif fk_end is not None and sim_tick >= fk_end and i / SIM_HZ >= duration - 5:
                if result_card is None and all(p.last for p in players):
                    result_card = draw_result(players)
                if result_card is not None:
                    canvas = result_card

            proc.stdin.write(canvas.tobytes())
    except BrokenPipeError:
        pass
    finally:
        proc.stdin.close()

    rc = proc.wait()
    if rc != 0:
        raise RuntimeError(f"ffmpeg composite failed with exit code {rc}")
    print(f"    wrote {output} in {time.monotonic() - t0:.1f}s")


@dataclass
class SimResult:
    seed: int
    demo_name: str
    input_log: Path
    id_a: int
    id_b: int
    first_tick: int
    fk_start: Optional[int]
    fk_end: Optional[int]
    kills_a: int
    kills_b: int
    total_kills: int
    time_ms: int


def client_name(token: str) -> str:
    # IW4 snapshots reserve the last byte of a 16-byte name for the terminator.
    if len(token) <= 15:
        return token
    compact = token.replace("_", "")
    return compact if 0 < len(compact) <= 15 else token[:15]


def run_single_simulation(
    iw4l_bin: Path,
    env: Dict[str, str],
    root: Path,
    workdir: Path,
    args: argparse.Namespace,
    safe_a: str,
    safe_b: str,
    name_a: str,
    name_b: str,
    seed: int,
    ts: int,
    prefix: Optional[str] = None,
) -> SimResult:
    demo_name = f"arena_{safe_a}_vs_{safe_b}_s{seed}_{ts}"
    input_log = workdir / f"inputs_s{seed}.jsonl"
    serve_env = dict(env)
    serve_env["IW4L_SOUND"] = "off"
    serve_env["IW4L_FAST_TICK"] = "1"
    serve_env["IW4L_BOT_CLASS"] = args.class_preset
    serve_env["IW4L_BOT_SEED"] = str(seed)
    serve_env["IW4L_BOT_INPUT_LOG"] = str(input_log)
    serve_env["IW4L_SCRIPT_DVARS"] = (
        f"set scr_dm_scorelimit {args.score}; "
        f"set scr_dm_timelimit {args.time_min}; "
        f"set scr_game_allowkillcam 0"
    )
    serve_cmds = (
        f"wait world; force_match_start; record {demo_name}; "
        f"bot add 1 brain={args.bot_a} name={client_name(safe_a)}; "
        f"bot add 1 brain={args.bot_b} name={client_name(safe_b)}; "
        f"wait match_end; bot stats; wait torn; stoprecord; quit"
    )
    serve_out = run_step(
        [str(iw4l_bin), "--gametype", "dm", "serve", args.zone, "--cmds", serve_cmds],
        serve_env,
        root,
        f"Simulating {name_a} ({args.bot_a}) vs {name_b} ({args.bot_b}) seed={seed} to {args.score} pts",
        prefix=prefix,
    )

    added_ids = [int(m.group(1)) for m in re.finditer(r"bots: add 1 .*?→ clients \[(\d+)\]", serve_out)]
    id_a = added_ids[0] if len(added_ids) >= 1 else 1
    id_b = added_ids[1] if len(added_ids) >= 2 else 2

    m_first = re.search(r"ARENA_RECORD_FIRST_TICK\s+(\d+)|record: first_tick=(\d+)", serve_out)
    first_tick = int(m_first.group(1) or m_first.group(2)) if m_first else 0
    m_fks = re.search(r"ARENA_FINAL_KILLCAM_START\s+(\d+)|record: final_killcam_start tick=(\d+)", serve_out)
    fk_start = int(m_fks.group(1) or m_fks.group(2)) if m_fks else None
    m_fke = re.search(r"ARENA_FINAL_KILLCAM_END\s+(\d+)|record: final_killcam_end tick=(\d+)", serve_out)
    fk_end = int(m_fke.group(1) or m_fke.group(2)) if m_fke else None

    kills_a = 0
    kills_b = 0
    time_ms = 0
    m_stats = re.search(r"ARENA_STATS\s+(\{.*\})", serve_out)
    if m_stats:
        try:
            st = json.loads(m_stats.group(1))
            time_ms = int(st.get("time_ms", 0))
            for b in st.get("bots", []):
                cid = int(b.get("client_id", -1))
                k = int(b.get("kills", 0))
                if cid == id_a:
                    kills_a = k
                elif cid == id_b:
                    kills_b = k
        except Exception:
            pass

    return SimResult(
        seed=seed,
        demo_name=demo_name,
        input_log=input_log,
        id_a=id_a,
        id_b=id_b,
        first_tick=first_tick,
        fk_start=fk_start,
        fk_end=fk_end,
        kills_a=kills_a,
        kills_b=kills_b,
        total_kills=kills_a + kills_b,
        time_ms=time_ms,
    )


def main() -> int:
    ap = argparse.ArgumentParser(description="Generate a 9:16 dual-FPV bot duel video with controller overlays.")
    ap.add_argument("bot_a", help="Top FPV BotBrain ID (e.g. kestrel)")
    ap.add_argument("bot_b", help="Bottom FPV BotBrain ID (e.g. default)")
    ap.add_argument("--name-a", default=None, help="Display nickname for Bot A (default: bot_a)")
    ap.add_argument("--name-b", default=None, help="Display nickname for Bot B (default: bot_b)")
    ap.add_argument("--color-a", type=parse_accent, default=ACCENT_A, help="Top player color (RRGGBB)")
    ap.add_argument("--color-b", type=parse_accent, default=ACCENT_B, help="Bottom player color (RRGGBB)")
    ap.add_argument("--score", type=int, default=1000, help="Score limit (default: 1000 = 20 kills)")
    ap.add_argument("--time-min", type=int, default=10, help="Time limit in minutes (default: 10)")
    ap.add_argument("--seed", type=int, default=1, help="Base bot RNG seed (default: 1)")
    ap.add_argument("--sims", type=int, default=1, help="Number of simulations to run; picks highest total kills (default: 1)")
    ap.add_argument("--sim-jobs", type=int, default=0, help="Max parallel simulations when --sims > 1 (default: min(sims, 5))")
    ap.add_argument("--zone", default="mp_rust", help="Map zone (default: mp_rust)")
    ap.add_argument("--class-preset", default="rust_sniper", help="Bot class preset (default: rust_sniper)")
    ap.add_argument("--fps", type=int, default=30, help="Output video FPS (default: 30)")
    ap.add_argument("--idle-threshold", type=float, default=20.0, help="Fast-forward no-kill gaps >= this many seconds (0 disables, default: 20)")
    ap.add_argument("--idle-speed", type=float, default=3.0, help="Speed multiplier for idle gaps (default: 3.0)")
    ap.add_argument("--idle-pre-kill", type=float, default=4.0, help="Seconds before next kill to return to 1x speed (default: 4.0)")
    ap.add_argument("--idle-post-kill", type=float, default=2.0, help="Seconds after a kill/start before fast-forward begins (default: 2.0)")
    ap.add_argument("--profile", default="play", help="Cargo profile for iw4l binary (default: play)")
    ap.add_argument("--out", default=None, help="Output MP4 path (default: iw4l-artifacts/renders/<name_a>_vs_<name_b>_seed<seed>.mp4)")
    ap.add_argument("--keep-temp", action="store_true", help="Keep intermediate POV videos and input log")
    ap.add_argument("--sequential", action="store_true", help="Render Top and Bottom FPVs sequentially instead of in parallel")
    args = ap.parse_args()
    if args.color_a == args.color_b:
        ap.error("choose distinct player colors")

    root = Path(__file__).resolve().parents[2]
    env = load_dotenv(root)
    if not env.get("IW4L_GAMES"):
        print("ERROR: IW4L_GAMES is not set (configure .env)", file=sys.stderr)
        return 1

    name_a = args.name_a or args.bot_a
    name_b = args.name_b or args.bot_b
    safe_a = re.sub(r"[^A-Za-z0-9_.-]+", "_", name_a)
    safe_b = re.sub(r"[^A-Za-z0-9_.-]+", "_", name_b)

    profile_dir = "debug" if args.profile == "dev" else args.profile
    iw4l_bin = root / "target" / profile_dir / "iw4l"
    run_step(
        [
            "cargo",
            "build",
            "--profile",
            args.profile,
            "-p",
            "launcher",
            "--features",
            "arena-brains",
        ],
        env,
        root,
        "Building iw4l (with arena-brains)",
    )

    ts = int(time.time())
    renders_dir = root / "iw4l-artifacts" / "renders"
    renders_dir.mkdir(parents=True, exist_ok=True)
    tmp_ctx = tempfile.TemporaryDirectory(prefix=".work_", dir=renders_dir)
    workdir = Path(tmp_ctx.name)
    if args.keep_temp:
        workdir = renders_dir / f"arena_{safe_a}_vs_{safe_b}_s{args.seed}_{ts}_work"
        workdir.mkdir(parents=True, exist_ok=True)
        tmp_ctx.cleanup()

    try:
        pov_a_mp4 = workdir / "pov_a.mp4"
        pov_b_mp4 = workdir / "pov_b.mp4"

        # 1. Headless match simulation(s) — pick highest total kills when --sims > 1
        num_sims = max(1, args.sims)
        if num_sims == 1:
            best = run_single_simulation(
                iw4l_bin, env, root, workdir, args, safe_a, safe_b, name_a, name_b, args.seed, ts
            )
        else:
            sim_jobs = args.sim_jobs if args.sim_jobs > 0 else min(num_sims, 5)
            seeds = [args.seed + i for i in range(num_sims)]
            print(
                f"\n==> Running {num_sims} simulations (seeds {seeds[0]}..{seeds[-1]}, {sim_jobs} concurrent) "
                f"to pick highest total kills",
                flush=True,
            )
            t_sims = time.monotonic()
            results: List[SimResult] = []
            with ThreadPoolExecutor(max_workers=sim_jobs) as pool:
                futs = [
                    pool.submit(
                        run_single_simulation,
                        iw4l_bin,
                        env,
                        root,
                        workdir,
                        args,
                        safe_a,
                        safe_b,
                        name_a,
                        name_b,
                        s,
                        ts,
                        f"s{s}",
                    )
                    for s in seeds
                ]
                for fut in futs:
                    results.append(fut.result())
            results.sort(key=lambda r: (-r.total_kills, abs(r.kills_a - r.kills_b), r.time_ms))
            best = results[0]
            print(f"\n==> Simulation summary ({time.monotonic() - t_sims:.1f}s):", flush=True)
            demos_dir = root / "iw4l-artifacts" / "demos"
            for r in results:
                mark = "  <-- SELECTED" if r.seed == best.seed else ""
                print(
                    f"    seed={r.seed:2d}: {name_a} {r.kills_a:2d} - {r.kills_b:2d} {name_b} "
                    f"(total={r.total_kills:2d}, time={r.time_ms / 1000.0:5.1f}s){mark}",
                    flush=True,
                )
                if r.seed != best.seed:
                    (demos_dir / f"{r.demo_name}.iw4ldemo").unlink(missing_ok=True)
                    r.input_log.unlink(missing_ok=True)

        demo_name = best.demo_name
        input_log = best.input_log
        id_a, id_b = best.id_a, best.id_b
        first_tick, fk_start, fk_end = best.first_tick, best.fk_start, best.fk_end
        out_path = (
            Path(args.out).resolve()
            if args.out
            else renders_dir / f"{safe_a}_vs_{safe_b}_seed{best.seed}.mp4"
        )
        print(
            f"    selected: seed={best.seed} ({name_a} {best.kills_a}-{best.kills_b} {name_b}, "
            f"total={best.total_kills}) id_a={id_a} id_b={id_b} first_tick={first_tick} final_killcam={fk_start}..{fk_end}"
        )

        # 2 & 3. Render Bot A and Bot B FPVs (in parallel by default)
        env_a = dict(env)
        env_a["IW4L_RENDER_POV"] = str(id_a)
        env_a["IW4L_RENDER_OUT"] = str(pov_a_mp4)
        env_a["IW4L_FILM_BATCH"] = "1"
        cmd_render = [str(iw4l_bin), "menu", "--cmds", f"render {demo_name} {args.fps}"]

        env_b = dict(env)
        env_b["IW4L_RENDER_POV"] = str(id_b)
        env_b["IW4L_RENDER_OUT"] = str(pov_b_mp4)
        env_b["IW4L_FILM_BATCH"] = "1"

        if args.sequential:
            run_step(cmd_render, env_a, root, f"Rendering Top FPV: {name_a} (client {id_a})")
            run_step(cmd_render, env_b, root, f"Rendering Bottom FPV: {name_b} (client {id_b})")
        else:
            print(
                f"\n==> Rendering Top ({name_a}, client {id_a}) & Bottom ({name_b}, client {id_b}) FPVs in parallel",
                flush=True,
            )
            t_par = time.monotonic()
            with ThreadPoolExecutor(max_workers=2) as pool:
                fut_a = pool.submit(
                    run_step,
                    cmd_render,
                    env_a,
                    root,
                    f"Rendering Top FPV: {name_a} (client {id_a})",
                    "top",
                )
                fut_b = pool.submit(
                    run_step,
                    cmd_render,
                    env_b,
                    root,
                    f"Rendering Bottom FPV: {name_b} (client {id_b})",
                    "bot",
                )
                fut_a.result()
                fut_b.result()
            print(f"    both POVs rendered in {time.monotonic() - t_par:.1f}s", flush=True)

        if not pov_a_mp4.exists() or not pov_b_mp4.exists():
            raise RuntimeError(
                f"Render finished without producing both POV files (pov_a={pov_a_mp4.exists()}, pov_b={pov_b_mp4.exists()}). "
                "Did the render window get closed prematurely?"
            )

        # 4. Composite vertical phone video with nicknames + live controllers + idle speedup
        inputs_by_client, minimap = load_input_log(input_log)
        composite_vertical_video(
            pov_a=pov_a_mp4,
            pov_b=pov_b_mp4,
            inputs_by_client=inputs_by_client,
            minimap=minimap,
            accent_a=args.color_a,
            accent_b=args.color_b,
            id_a=id_a,
            id_b=id_b,
            name_a=name_a,
            name_b=name_b,
            first_tick=first_tick,
            fk_start=fk_start,
            fk_end=fk_end,
            output=out_path,
            fps=args.fps,
            idle_threshold=args.idle_threshold,
            idle_speed=args.idle_speed,
            idle_pre_kill=args.idle_pre_kill,
            idle_post_kill=args.idle_post_kill,
        )
        print(f"\nDONE: {out_path}")
        return 0
    finally:
        if not args.keep_temp:
            tmp_ctx.cleanup()


if __name__ == "__main__":
    sys.exit(main())
