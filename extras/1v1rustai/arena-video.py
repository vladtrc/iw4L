#!/usr/bin/env python3
"""Generate a vertical 9:16 (1080x1920) dual-FPV phone video for an IW4L 1v1 bot match.

Pipeline:
  1. Run a fast headless `serve` match between two registered BotBrain IDs,
     recording both the `.iw4ldemo` (through final killcam) and per-tick bot inputs.
  2. Render two deterministic FPV videos from that single demo (Bot A POV and Bot B POV).
  3. Composite top/bottom FPVs + live nickname badges + animated controller input icons
     into a vertical 1080x1920 MP4 via Pillow + ffmpeg.

Usage:
  python3 extras/1v1rustai/arena-video.py kestrel default
  python3 extras/1v1rustai/arena-video.py kestrel default --name-a codex-kestrel --name-b default --score 1000 --fps 30
"""

from __future__ import annotations

import argparse
from concurrent.futures import ThreadPoolExecutor
import json
import math
import os
import re
import subprocess
import sys
import tempfile
import time
from dataclasses import dataclass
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

ACCENT_A = (56, 189, 248, 255)   # Sky cyan
ACCENT_B = (249, 115, 22, 255)   # Vivid orange
BG_CARD = (12, 16, 24, 200)
BORDER_CARD = (255, 255, 255, 42)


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


CTRL_W = 248
CTRL_H = 144


def _centered_text(
    draw: ImageDraw.ImageDraw,
    cx: float,
    cy: float,
    text: str,
    font: ImageFont.ImageFont,
    fill: Tuple[int, int, int, int],
) -> None:
    bb = draw.textbbox((0, 0), text, font=font)
    tw, th = bb[2] - bb[0], bb[3] - bb[1]
    draw.text((cx - tw / 2 - bb[0], cy - th / 2 - bb[1]), text, font=font, fill=fill)


def draw_controller(
    inp: Optional[TickInput],
    dyaw: float,
    dpitch: float,
    weap_switched: bool,
    accent: Tuple[int, int, int, int],
    font_btn: ImageFont.ImageFont,
    font_trig: ImageFont.ImageFont,
    scale: int = 2,
) -> Image.Image:
    """Draw a crisp, modern standalone gamepad showing live bot inputs."""
    base_w, base_h = 320, 186
    w, h = base_w * scale, base_h * scale
    img = Image.new("RGBA", (w, h), (0, 0, 0, 0))
    glow = Image.new("RGBA", (w, h), (0, 0, 0, 0))
    dg = ImageDraw.Draw(glow)
    s = scale

    btn = inp.btn if inp else 0
    fwd = inp.fwd if inp else 0
    right = inp.right if inp else 0

    ads_on = bool(btn & BTN_ADS)
    atk_on = bool(btn & BTN_ATTACK)
    sprint_on = bool(btn & BTN_SPRINT)
    melee_on = bool(btn & BTN_MELEE)
    jump_on = bool(btn & BTN_JUMP)
    crouch_on = bool(btn & (BTN_CROUCH | BTN_PRONE))
    reload_on = bool(btn & (BTN_RELOAD | BTN_USE | BTN_USE_RELOAD))
    frag_on = bool(btn & BTN_FRAG)
    smoke_on = bool(btn & BTN_SMOKE)

    # Soft drop shadow under controller silhouette
    shadow = Image.new("RGBA", (w, h), (0, 0, 0, 0))
    ds = ImageDraw.Draw(shadow)
    sh_col = (0, 0, 0, 150)
    ds.ellipse([22 * s, 56 * s, 114 * s, 178 * s], fill=sh_col)
    ds.ellipse([206 * s, 56 * s, 298 * s, 178 * s], fill=sh_col)
    ds.rounded_rectangle([40 * s, 48 * s, 280 * s, 144 * s], radius=40 * s, fill=sh_col)
    shadow = shadow.filter(ImageFilter.GaussianBlur(radius=6 * s))
    img.alpha_composite(shadow)

    # Pre-glow for active triggers/buttons
    if ads_on:
        dg.rounded_rectangle([36 * s, 4 * s, 102 * s, 28 * s], radius=10 * s, fill=(56, 220, 255, 220))
    if atk_on:
        dg.rounded_rectangle([218 * s, 4 * s, 284 * s, 28 * s], radius=10 * s, fill=(255, 68, 58, 230))
    if smoke_on:
        dg.rounded_rectangle([42 * s, 28 * s, 108 * s, 44 * s], radius=7 * s, fill=(125, 211, 252, 210))
    if frag_on:
        dg.rounded_rectangle([212 * s, 28 * s, 278 * s, 44 * s], radius=7 * s, fill=(251, 191, 36, 220))

    fb_cx, fb_cy = 238 * s, 88 * s
    off_d = 21 * s
    gr = 14 * s
    if weap_switched:
        dg.ellipse([fb_cx - gr, fb_cy - off_d - gr, fb_cx + gr, fb_cy - off_d + gr], fill=(250, 204, 21, 215))
    if crouch_on:
        dg.ellipse([fb_cx + off_d - gr, fb_cy - gr, fb_cx + off_d + gr, fb_cy + gr], fill=(248, 113, 113, 215))
    if jump_on:
        dg.ellipse([fb_cx - gr, fb_cy + off_d - gr, fb_cx + gr, fb_cy + off_d + gr], fill=(74, 222, 128, 215))
    if reload_on:
        dg.ellipse([fb_cx - off_d - gr, fb_cy - gr, fb_cx - off_d + gr, fb_cy + gr], fill=(96, 165, 250, 215))

    glow = glow.filter(ImageFilter.GaussianBlur(radius=6 * s))
    img.alpha_composite(glow)

    d = ImageDraw.Draw(img)

    body_outer = (18, 23, 35, 232)
    body_inner = (26, 33, 49, 238)
    rim = (210, 224, 245, 175)
    subtle_rim = (150, 168, 196, 115)
    off_trig = (34, 42, 60, 225)
    off_btn = (40, 49, 68, 235)

    # --- Top triggers (L2 / R2) ---
    l2_fill = (56, 220, 255, 255) if ads_on else off_trig
    r2_fill = (255, 72, 64, 255) if atk_on else off_trig
    d.rounded_rectangle([40 * s, 8 * s, 98 * s, 27 * s], radius=8 * s, fill=l2_fill, outline=rim, width=2 * s)
    d.rounded_rectangle([222 * s, 8 * s, 280 * s, 27 * s], radius=8 * s, fill=r2_fill, outline=rim, width=2 * s)
    _centered_text(d, 69 * s, 17.5 * s, "L2", font_trig, (10, 14, 22, 255) if ads_on else (180, 196, 220, 210))
    _centered_text(d, 251 * s, 17.5 * s, "R2", font_trig, (255, 255, 255, 255) if atk_on else (180, 196, 220, 210))

    # --- Bumpers (L1 / R1) ---
    l1_fill = (125, 211, 252, 255) if smoke_on else (42, 52, 72, 228)
    r1_fill = (251, 191, 36, 255) if frag_on else (42, 52, 72, 228)
    d.rounded_rectangle([46 * s, 30 * s, 106 * s, 44 * s], radius=6 * s, fill=l1_fill, outline=subtle_rim, width=1 * s)
    d.rounded_rectangle([214 * s, 30 * s, 274 * s, 44 * s], radius=6 * s, fill=r1_fill, outline=subtle_rim, width=1 * s)
    _centered_text(d, 76 * s, 37 * s, "L1", font_trig, (10, 14, 22, 255) if smoke_on else (165, 180, 205, 190))
    _centered_text(d, 244 * s, 37 * s, "R1", font_trig, (10, 14, 22, 255) if frag_on else (165, 180, 205, 190))

    # --- Ergonomic controller shell ---
    # Outer silhouette with rim
    d.ellipse([22 * s, 50 * s, 114 * s, 174 * s], fill=body_outer, outline=rim, width=2 * s)
    d.ellipse([206 * s, 50 * s, 298 * s, 174 * s], fill=body_outer, outline=rim, width=2 * s)
    d.rounded_rectangle([38 * s, 44 * s, 282 * s, 140 * s], radius=38 * s, fill=body_outer, outline=rim, width=2 * s)
    # Seamless interior fill
    d.rounded_rectangle([41 * s, 47 * s, 279 * s, 137 * s], radius=35 * s, fill=body_inner)
    d.ellipse([25 * s, 53 * s, 111 * s, 171 * s], fill=body_inner)
    d.ellipse([209 * s, 53 * s, 295 * s, 171 * s], fill=body_inner)

    # Center touchpad + colored lightbar
    d.rounded_rectangle([126 * s, 50 * s, 194 * s, 86 * s], radius=9 * s, fill=(14, 18, 28, 240), outline=subtle_rim, width=1 * s)
    d.rounded_rectangle([134 * s, 53 * s, 186 * s, 58 * s], radius=3 * s, fill=accent)

    # --- Left Analog Stick (Movement + Sprint L3) ---
    ls_cx, ls_cy = 84 * s, 88 * s
    ls_r = 24 * s
    d.ellipse([ls_cx - ls_r, ls_cy - ls_r, ls_cx + ls_r, ls_cy + ls_r], fill=(11, 15, 24, 245), outline=subtle_rim, width=2 * s)
    nx = max(-1.0, min(1.0, right / 127.0))
    ny = max(-1.0, min(1.0, -fwd / 127.0))
    mag = math.hypot(nx, ny)
    if mag > 1.0:
        nx /= mag
        ny /= mag
    kx = ls_cx + int(nx * 12 * s)
    ky = ls_cy + int(ny * 12 * s)
    kr = 14 * s
    ls_col = (74, 222, 128, 255) if sprint_on else ((226, 238, 255, 255) if mag > 0.1 else (96, 112, 140, 240))
    d.ellipse([kx - kr, ky - kr, kx + kr, ky + kr], fill=ls_col, outline=(255, 255, 255, 220), width=2 * s)
    d.ellipse([kx - 7 * s, ky - 7 * s, kx + 7 * s, ky + 7 * s], outline=(16, 22, 34, 140), width=1 * s)

    # --- D-pad (lower-left) ---
    dp_x, dp_y = 122 * s, 118 * s
    d.rounded_rectangle([dp_x - 6 * s, dp_y - 16 * s, dp_x + 6 * s, dp_y + 16 * s], radius=3 * s, fill=(36, 44, 62, 235), outline=subtle_rim, width=1 * s)
    d.rounded_rectangle([dp_x - 16 * s, dp_y - 6 * s, dp_x + 16 * s, dp_y + 6 * s], radius=3 * s, fill=(36, 44, 62, 235), outline=subtle_rim, width=1 * s)
    d.rectangle([dp_x - 5 * s, dp_y - 5 * s, dp_x + 5 * s, dp_y + 5 * s], fill=(36, 44, 62, 235))

    # --- Right Analog Stick (Aim delta + Melee R3) ---
    rs_cx, rs_cy = 192 * s, 118 * s
    rs_r = 22 * s
    d.ellipse([rs_cx - rs_r, rs_cy - rs_r, rs_cx + rs_r, rs_cy + rs_r], fill=(11, 15, 24, 245), outline=subtle_rim, width=2 * s)
    rx = max(-1.0, min(1.0, -dyaw / 18.0))
    ry = max(-1.0, min(1.0, dpitch / 12.0))
    rmag = math.hypot(rx, ry)
    if rmag > 1.0:
        rx /= rmag
        ry /= rmag
    rkx = rs_cx + int(rx * 11 * s)
    rky = rs_cy + int(ry * 11 * s)
    rkr = 13 * s
    rs_col = (255, 86, 86, 255) if melee_on else ((250, 204, 21, 255) if rmag > 0.15 else (96, 112, 140, 240))
    d.ellipse([rkx - rkr, rky - rkr, rkx + rkr, rky + rkr], fill=rs_col, outline=(255, 255, 255, 220), width=2 * s)
    d.ellipse([rkx - 6 * s, rky - 6 * s, rkx + 6 * s, rky + 6 * s], outline=(16, 22, 34, 140), width=1 * s)

    # --- Face Buttons (Y top, B right, A bottom, X left) ---
    br = 10 * s
    buttons_spec = [
        (fb_cx, fb_cy - off_d, "Y", weap_switched, (250, 204, 21, 255), (16, 20, 28, 255)),
        (fb_cx + off_d, fb_cy, "B", crouch_on, (248, 113, 113, 255), (255, 255, 255, 255)),
        (fb_cx, fb_cy + off_d, "A", jump_on, (74, 222, 128, 255), (16, 20, 28, 255)),
        (fb_cx - off_d, fb_cy, "X", reload_on, (96, 165, 250, 255), (255, 255, 255, 255)),
    ]
    for bx, by, lbl, active, active_col, active_txt in buttons_spec:
        fill = active_col if active else off_btn
        txt_col = active_txt if active else (175, 190, 215, 200)
        d.ellipse([bx - br, by - br, bx + br, by + br], fill=fill, outline=rim if active else subtle_rim, width=2 * s)
        _centered_text(d, bx, by, lbl, font_btn, txt_col)

    return img.resize((CTRL_W, CTRL_H), Image.Resampling.LANCZOS)


def draw_center_hud(
    canvas: Image.Image,
    name_a: str,
    score_a: int,
    ctrl_a: Image.Image,
    name_b: str,
    score_b: int,
    ctrl_b: Image.Image,
    font_name: ImageFont.ImageFont,
    font_score: ImageFont.ImageFont,
) -> None:
    """Draw the two-row center HUD right across the split seam:
      Row 1 (above seam):  [cyan] player1  score      <controller1>
      Row 2 (below seam):  [orng] player2  score      <controller2>
    """
    d = ImageDraw.Draw(canvas)
    # Sleek center divider line
    d.rectangle([0, HALF_H - 2, OUT_W, HALF_H + 2], fill=(10, 13, 20, 230))
    d.rectangle([0, HALF_H - 1, OUT_W, HALF_H], fill=(255, 255, 255, 70))

    row_h = CTRL_H + 14
    gap = 10
    rows = [
        (HALF_H - gap - row_h, name_a, score_a, ctrl_a, ACCENT_A),
        (HALF_H + gap, name_b, score_b, ctrl_b, ACCENT_B),
    ]

    pad_x = 28
    for ry, name, score, ctrl_img, accent in rows:
        cy = ry + row_h / 2
        # Soft dark pill behind the left nickname + score block
        score_str = str(score)
        bb_n = d.textbbox((0, 0), name, font=font_name)
        bb_s = d.textbbox((0, 0), score_str, font=font_score)
        nw = bb_n[2] - bb_n[0]
        sw = bb_s[2] - bb_s[0]

        pill_x = pad_x
        pill_h = 84
        pill_y = int(cy - pill_h / 2)
        bar_w = 8
        inner_gap = 26
        pill_w = min(OUT_W - CTRL_W - pad_x * 2 - 24, 24 + bar_w + 18 + nw + inner_gap + sw + 28)

        d.rounded_rectangle(
            [pill_x, pill_y, pill_x + pill_w, pill_y + pill_h],
            radius=20,
            fill=(10, 14, 22, 224),
            outline=(255, 255, 255, 95),
            width=2,
        )
        # Left colored accent stripe
        d.rounded_rectangle(
            [pill_x + 12, pill_y + 14, pill_x + 12 + bar_w, pill_y + pill_h - 14],
            radius=4,
            fill=accent,
        )

        # Nickname + in-game score (e.g. 50, 100, ..., 1000)
        nx = pill_x + 12 + bar_w + 18
        _centered_text(d, nx + nw / 2, cy, name, font_name, (242, 247, 255, 255))
        sx = nx + nw + inner_gap
        _centered_text(d, sx + sw / 2, cy, score_str, font_score, accent)

        # Standalone controller on the right side of the same row
        ctrl_x = OUT_W - pad_x - CTRL_W
        ctrl_y = int(cy - CTRL_H / 2)
        canvas.alpha_composite(ctrl_img, (ctrl_x, ctrl_y))


def draw_ff_badge(canvas: Image.Image, speed: float, font: ImageFont.ImageFont) -> None:
    """Draw a sleek '>> 3x' fast-forward indicator pill at top-center."""
    d = ImageDraw.Draw(canvas)
    label = f">> {speed:g}x"
    bb = d.textbbox((0, 0), label, font=font)
    tw = bb[2] - bb[0]
    th = bb[3] - bb[1]
    pill_w = tw + 44
    pill_h = th + 24
    x0 = (OUT_W - pill_w) // 2
    y0 = 28
    d.rounded_rectangle(
        [x0, y0, x0 + pill_w, y0 + pill_h],
        radius=pill_h // 2,
        fill=(12, 16, 26, 224),
        outline=(250, 204, 21, 240),
        width=3,
    )
    _centered_text(d, OUT_W / 2, y0 + pill_h / 2, label, font, (250, 204, 21, 255))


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
                "color=c=black:s=64x64:d=0.05",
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


def load_input_log(path: Path) -> Dict[int, Dict[int, TickInput]]:
    by_client: Dict[int, Dict[int, TickInput]] = {}
    if not path.exists():
        return by_client
    with path.open() as f:
        for line in f:
            line = line.strip()
            if not line:
                continue
            row = json.loads(line)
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
            )
    return by_client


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

    if fk_start_sec is not None:
        # Split-screen during match, seamlessly switching to single-screen final killcam
        # (crisp 16:9 centered over dimmed blurred full-height backdrop) at fk_start_sec.
        filter_parts = [
            "[0:v]split=3[a_top][a_fk_bg][a_fk_fg]",
            f"[a_top]scale=-2:{HALF_H}:flags=lanczos,crop={OUT_W}:{HALF_H}:(iw-{OUT_W})/2:0,setsar=1[top]",
            f"[1:v]scale=-2:{HALF_H}:flags=lanczos,crop={OUT_W}:{HALF_H}:(iw-{OUT_W})/2:0,setsar=1[bot]",
            "[top][bot]vstack=inputs=2[stacked]",
            "[stacked][2:v]overlay=0:0:shortest=1:eof_action=pass[dual_hud]",
            f"[a_fk_bg]scale=-2:{OUT_H}:flags=bilinear,crop={OUT_W}:{OUT_H}:(iw-{OUT_W})/2:0,boxblur=28:2,eq=brightness=-0.18,setsar=1[fk_bg]",
            f"[a_fk_fg]scale={OUT_W}:-2:flags=lanczos,setsar=1[fk_fg]",
            "[fk_bg][fk_fg]overlay=(W-w)/2:(H-h)/2[fk_full]",
            f"[dual_hud][fk_full]overlay=0:0:enable='gte(t,{fk_start_sec:.3f})'[vbase]",
        ]
    else:
        filter_parts = [
            f"[0:v]scale=-2:{HALF_H}:flags=lanczos,crop={OUT_W}:{HALF_H}:(iw-{OUT_W})/2:0,setsar=1[top]",
            f"[1:v]scale=-2:{HALF_H}:flags=lanczos,crop={OUT_W}:{HALF_H}:(iw-{OUT_W})/2:0,setsar=1[bot]",
            "[top][bot]vstack=inputs=2[stacked]",
            "[stacked][2:v]overlay=0:0:shortest=1:eof_action=pass[vbase]",
        ]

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

    font_score = load_font(48, bold=True, mono=True)
    font_name = load_font(30, bold=True, mono=True)
    font_btn = load_font(22, bold=True, mono=True)
    font_trig = load_font(18, bold=True, mono=True)
    font_ff = load_font(32, bold=True, mono=True)

    map_a = inputs_by_client.get(id_a, {})
    map_b = inputs_by_client.get(id_b, {})

    last_a: Optional[TickInput] = None
    last_b: Optional[TickInput] = None
    prev_yaw_a: Optional[float] = None
    prev_pitch_a: Optional[float] = None
    prev_yaw_b: Optional[float] = None
    prev_pitch_b: Optional[float] = None
    weap_flash_a = 0
    weap_flash_b = 0

    try:
        for i in range(total_overlay_frames):
            sim_tick = first_tick + i
            cur_a = map_a.get(sim_tick)
            cur_b = map_b.get(sim_tick)

            dyaw_a = dpitch_a = 0.0
            if cur_a is not None:
                if prev_yaw_a is not None and prev_pitch_a is not None:
                    dyaw_a = angle_delta_deg(cur_a.yaw, prev_yaw_a)
                    dpitch_a = cur_a.pitch - prev_pitch_a
                if last_a is not None and cur_a.weap != last_a.weap:
                    weap_flash_a = 6
                prev_yaw_a, prev_pitch_a = cur_a.yaw, cur_a.pitch
                last_a = cur_a
            elif last_a is not None:
                # Bot is dead/respawning or postgame: clear active buttons but keep score
                cur_a = TickInput(
                    tick=sim_tick,
                    ms=last_a.ms,
                    btn=0,
                    fwd=0,
                    right=0,
                    pitch=last_a.pitch,
                    yaw=last_a.yaw,
                    weap=last_a.weap,
                    ads=0.0,
                    hp=0,
                    kills=last_a.kills,
                    deaths=last_a.deaths,
                    score=last_a.score,
                )

            dyaw_b = dpitch_b = 0.0
            if cur_b is not None:
                if prev_yaw_b is not None and prev_pitch_b is not None:
                    dyaw_b = angle_delta_deg(cur_b.yaw, prev_yaw_b)
                    dpitch_b = cur_b.pitch - prev_pitch_b
                if last_b is not None and cur_b.weap != last_b.weap:
                    weap_flash_b = 6
                prev_yaw_b, prev_pitch_b = cur_b.yaw, cur_b.pitch
                last_b = cur_b
            elif last_b is not None:
                cur_b = TickInput(
                    tick=sim_tick,
                    ms=last_b.ms,
                    btn=0,
                    fwd=0,
                    right=0,
                    pitch=last_b.pitch,
                    yaw=last_b.yaw,
                    weap=last_b.weap,
                    ads=0.0,
                    hp=0,
                    kills=last_b.kills,
                    deaths=last_b.deaths,
                    score=last_b.score,
                )

            in_fk = fk_start is not None and sim_tick >= fk_start

            canvas = Image.new("RGBA", (OUT_W, OUT_H), (0, 0, 0, 0))
            if not in_fk:
                ctrl_a = draw_controller(
                    cur_a,
                    dyaw_a,
                    dpitch_a,
                    weap_flash_a > 0,
                    ACCENT_A,
                    font_btn=font_btn,
                    font_trig=font_trig,
                )
                ctrl_b = draw_controller(
                    cur_b,
                    dyaw_b,
                    dpitch_b,
                    weap_flash_b > 0,
                    ACCENT_B,
                    font_btn=font_btn,
                    font_trig=font_trig,
                )
                draw_center_hud(
                    canvas,
                    name_a=name_a,
                    score_a=last_a.score if last_a else 0,
                    ctrl_a=ctrl_a,
                    name_b=name_b,
                    score_b=last_b.score if last_b else 0,
                    ctrl_b=ctrl_b,
                    font_name=font_name,
                    font_score=font_score,
                )
                sim_sec = i / float(SIM_HZ)
                if any(s <= sim_sec < e for s, e in ff_intervals):
                    draw_ff_badge(canvas, idle_speed, font_ff)

            if weap_flash_a > 0:
                weap_flash_a -= 1
            if weap_flash_b > 0:
                weap_flash_b -= 1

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
        f"bot add 1 brain={args.bot_a} name={safe_a}; "
        f"bot add 1 brain={args.bot_b} name={safe_b}; "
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
        inputs_by_client = load_input_log(input_log)
        composite_vertical_video(
            pov_a=pov_a_mp4,
            pov_b=pov_b_mp4,
            inputs_by_client=inputs_by_client,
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
