"""Translate native primary light poses, cones and linear colour into Cycles lighting."""

import math
import json
import bpy
from mathutils import Vector


def install(scene, zone, root, world_offset=(0, 0, 0)):
    lights = root / f"material-library-{zone}" / "lights.json"
    if not lights.exists():
        return False
    collection = bpy.data.collections.new(f"{zone} primary lights")
    scene.collection.children.link(collection)
    for i, src in enumerate(json.loads(lights.read_text())):
        typ = {1: "SUN", 2: "SPOT", 3: "POINT"}.get(src["type"])
        intensity = max(src["color"])
        if not typ or intensity <= 0:
            continue
        name = src["name"] or f"{zone} light {i}"
        data = bpy.data.lights.new(name, typ)
        obj = bpy.data.objects.new(name, data)
        collection.objects.link(obj)
        obj.location = Vector(src["origin"]) * 0.0254 + Vector(world_offset)
        direction = Vector(src["direction"])
        if direction.length:
            obj.rotation_euler = (-direction).to_track_quat("-Z", "Y").to_euler()
        data.color = [min(1, max(0, c / intensity)) for c in src["color"]]
        if typ == "SUN":
            data.energy = intensity * 2.0
            data.angle = 0.045
        else:
            radius = max(0.1, src["radius"] * 0.0254)
            data.energy = intensity * radius * radius * 12
            data.shadow_soft_size = min(0.32, max(0.035, radius * 0.025))
            data.use_custom_distance = True
            data.cutoff_distance = radius
            if typ == "SPOT":
                angle = lambda x: 2 * math.acos(min(1, max(-1, x)))
                outer = angle(src["cos_outer"])
                inner = angle(src["cos_inner"])
                data.spot_size = max(0.025, min(math.pi, outer))
                data.spot_blend = min(1, max(0, 1 - inner / max(0.0001, outer)))
    return bool(collection.objects)
