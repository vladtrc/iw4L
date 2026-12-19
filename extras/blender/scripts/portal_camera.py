"""Portal camera transform and aperture corners in Blender scene meters, from IW4L scene data."""

import math
import numpy as np

INCH = 0.0254


def frame(world):
    out = np.eye(4)
    out[:3, :3] = np.asarray(world["axes"]).T
    out[:3, 3] = np.asarray(world["origin"]) * INCH
    return out


def camera_link(scene, src):
    pair = scene["portals"][0]
    a, b = (
        (pair["a"], pair["b"]) if pair["a"]["world"] == src else (pair["b"], pair["a"])
    )
    n = np.asarray(b["normal"]) * (-1 if pair["flip"] else 1)
    yaw = math.atan2(n[1], n[0]) - math.atan2(a["normal"][1], a["normal"][0])
    c, s = math.cos(yaw), math.sin(yaw)
    rot = np.array([[c, -s, 0], [s, c, 0], [0, 0, 1]])
    link = np.eye(4)
    link[:3, :3] = rot
    link[:3, 3] = (np.asarray(b["base"]) - rot @ a["base"]) * INCH
    return (
        frame(scene["placements"][b["world"]])
        @ link
        @ np.linalg.inv(frame(scene["placements"][a["world"]]))
    )


def corners(scene, world):
    pair = scene["portals"][0]
    door = next(d for d in [pair["a"], pair["b"]] if d["world"] == world)
    n = door["normal"]
    right = np.array([-n[1], n[0], 0]) * door["width"] / 2
    up = np.array([0, 0, door["height"]])
    origin = np.asarray(door["base"])
    return np.array(
        [
            (
                frame(scene["placements"][world])
                @ np.r_[(origin + x * right + y * up) * INCH, 1]
            )[:3]
            for x, y in [(-1, 0), (1, 0), (1, 1), (-1, 1)]
        ]
    )
