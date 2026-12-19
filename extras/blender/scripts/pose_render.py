"""Render one recorded draw submission. Arguments: frame JSON, world glTF, output PNG."""

import sys
import os
from pathlib import Path
import math
import bpy
import numpy as np
from mathutils import Matrix

sys.path.insert(0, str(Path(__file__).parent))
from native_geometry import document, geom, matrix

frame_path, world, output = map(Path, sys.argv[sys.argv.index("--") + 1 :])
frame = document(frame_path)
bpy.ops.wm.read_factory_settings(use_empty=True)
from portal_camera import camera_link, frame as placement
from surface_layers import apply_multiply_decal, separate_layers
from portal_visibility import build as build_portal, restrict

layout_path = os.environ.get("IW4L_FILM_LAYOUT")
layout = document(Path(layout_path)) if layout_path else None
root = frame_path.parent.parent.parent
zones = (
    [f"world-{i}" for i in range(len(layout["worlds"]))]
    if layout
    else [world.parent.name]
)
scene = bpy.context.scene
world_objects = [[], []]
world_mats = [set(), set()]
fold = np.eye(4) if not layout else camera_link(layout, 1)
map_paths = (
    [world] if not layout else [root / "worlds" / zone / "scene.gltf" for zone in zones]
)
for side, path in enumerate(map_paths):
    before = set(bpy.data.objects)
    bpy.ops.import_scene.gltf(filepath=str(path))
    world_objects[side] = list(set(bpy.data.objects) - before)
    if layout:
        adjust = Matrix(
            (
                (fold if side == 1 else np.eye(4))
                @ placement(layout["placements"][side])
            ).tolist()
        )
        for obj in world_objects[side]:
            if not obj.parent:
                obj.matrix_world = adjust @ obj.matrix_world
    for obj in world_objects[side]:
        if obj.type == "MESH":
            if obj.name.split(".")[0] == "World":
                separate_layers(obj)
            for slot in obj.material_slots:
                if slot.material:
                    world_mats[side].add(slot.material)
bpy.ops.object.camera_add()
cam = bpy.context.object
cam.rotation_mode = "QUATERNION"


def owner(point):
    if not layout:
        return 0
    return min(
        range(2),
        key=lambda i: np.linalg.norm(
            point - np.asarray(layout["placements"][i]["origin"]) * 0.0254
        ),
    )


def update_camera(frame):
    transform = matrix(frame["camera"]).copy()
    transform[:3, 3] *= 0.0254
    side = frame.get("world")
    if side is None:
        side = owner(transform[:3, 3])
    cam["iw4l_world"] = int(side)
    if layout and side == 1:
        transform = fold @ transform
    cam.matrix_world = Matrix(transform.tolist())
    scene.camera = cam
    cam.data.clip_start = 0.001
    cam.data.clip_end = 2000
    cam.data.sensor_fit = "VERTICAL"
    vfov = frame["projection"] or frame["fpv_projection"]
    cam.data.lens = cam.data.sensor_height / (2 * math.tan(vfov / 2))
    return vfov


vfov = update_camera(frame)
materials = {}
world_material_names = {
    mat.name.replace("/", "_"): mat for subset in world_mats for mat in subset
}
objects = {}


def make_object(key, points, faces, uv, tex, kind, side):
    mesh = bpy.data.meshes.new(str(key))
    mesh.from_pydata(points.tolist(), [], faces.tolist())
    mesh.update()
    mesh.polygons.foreach_set("use_smooth", np.ones(len(mesh.polygons), dtype=bool))
    layer = mesh.uv_layers.new()
    layer.data.foreach_set("uv", uv[faces.ravel()].astype("f").ravel())
    obj = bpy.data.objects.new(str(key), mesh)
    scene.collection.objects.link(obj)
    if kind == "fpv":
        obj.parent = cam
    elif kind == "missiles":
        obj["iw4l_projectile_id"] = key[1][-1]
    if tex and tex.startswith("@material:") and tex not in materials:
        tag = tex.split(":", 1)[1].split("-", 1)[-1]
        source = world_material_names.get(tag)
        if source:
            materials[tex] = source.copy()
        else:
            print("Missing native surface texture", tag, flush=True)
            missing = bpy.data.materials.new(tag)
            if tag.endswith(("_player_icon", "_clan_tag")):
                # These runtime weapon overlays are transparent without a player graphic.
                missing.use_nodes = True
                tree = missing.node_tree
                tree.links.new(tree.nodes.new("ShaderNodeBsdfTransparent").outputs[0],
                               tree.nodes["Material Output"].inputs["Surface"])
            materials[tex] = missing
    if tex and tex not in materials:
        from packed_image import load_color

        path = frame_path.parent / tex
        tag = path.name.lower()
        img = load_color(path, opaque=not tag.endswith(("_alpha", "_player_icon", "_clan_tag")))
        mat = bpy.data.materials.new(Path(tex).name)
        mat.use_nodes = True
        node = mat.node_tree.nodes.new("ShaderNodeTexImage")
        node.image = img
        mat.node_tree.links.new(
            node.outputs["Color"],
            mat.node_tree.nodes.get("Principled BSDF").inputs["Base Color"],
        )
        shader = mat.node_tree.nodes.get("Principled BSDF")
        for suffix in ("normal", "specular"):
            detail = path.with_name(f"{path.name}.{suffix}")
            if not detail.is_file():
                continue
            texture = mat.node_tree.nodes.new("ShaderNodeTexImage")
            texture.image = load_color(detail, opaque=True, non_color=True)
            if suffix == "normal":
                normal = mat.node_tree.nodes.new("ShaderNodeNormalMap")
                mat.node_tree.links.new(texture.outputs["Color"], normal.inputs["Color"])
                mat.node_tree.links.new(normal.outputs["Normal"], shader.inputs["Normal"])
            else:
                roughness = mat.node_tree.nodes.new("ShaderNodeMapRange")
                roughness.inputs["From Max"].default_value = 0.8
                roughness.inputs["To Min"].default_value = 0.60
                roughness.inputs["To Max"].default_value = 0.25
                mat.node_tree.links.new(texture.outputs["Color"], roughness.inputs["Value"])
                mat.node_tree.links.new(roughness.outputs["Result"], shader.inputs["Roughness"])
        if "lens" in tag or "watchglass" in tag:
            shader.inputs["Coat Weight"].default_value = 1
            shader.inputs["Coat Roughness"].default_value = 0.045
            shader.inputs["Roughness"].default_value = 0.10
        if tag.endswith(("_alpha", "_player_icon", "_clan_tag")):
            mat.node_tree.links.new(node.outputs["Alpha"], shader.inputs["Alpha"])
        materials[tex] = mat
    if layout and kind != "fpv":
        material_key = (tex, side)
        if material_key not in materials:
            mat = (
                materials[tex].copy()
                if tex
                else bpy.data.materials.new(f"Native surface {side}")
            )
            mat.use_nodes = True
            materials[material_key] = mat
            world_mats[side].add(mat)
        mesh.materials.append(materials[material_key])
    elif tex:
        mesh.materials.append(materials[tex])
    return obj


def set_visibility(obj, hidden, n):
    obj.hide_render = hidden
    obj.keyframe_insert(data_path="hide_render", frame=n)
    if "iw4l_projectile_id" in obj:
        obj.hide_viewport = hidden
        obj.keyframe_insert(data_path="hide_viewport", frame=n)


film_mode = frame_path.name.startswith("sample-")
pattern = "sample-*.json" if film_mode else "frame-*.json"
sequence = (
    sorted(frame_path.parent.glob(pattern))
    if output.suffix == ".blend"
    else [frame_path]
)
if os.environ.get("IW4L_FILM_TICKS"):
    lo, hi = map(int, os.environ["IW4L_FILM_TICKS"].split("-"))
    sequence = [p for p in sequence if lo <= int(p.stem.split("-")[-1]) <= hi]


def timeline(frame):
    return frame["film_frame"] if film_mode else frame["tick"]


first = timeline(document(sequence[0]))
last_visible = set()
last_points = {}
last_sample = {}
for source in sequence:
    frame = document(source)
    n = timeline(frame) - first + 1
    vfov = update_camera(frame)
    cam.keyframe_insert(data_path='["iw4l_world"]', frame=n)
    for channel in ["location", "rotation_quaternion"]:
        cam.keyframe_insert(data_path=channel, frame=n)
    cam.data.keyframe_insert(data_path="lens", frame=n)
    visible = set()
    for kind in ["fpv", "bodies", "items", "scripted", "missiles"]:
        for key, points, uv, faces, tex in geom(source.parent, frame, kind):
            side = 0 if kind == "fpv" else owner(points[0])
            if layout and side == 1:
                points = points @ fold[:3, :3].T + fold[:3, 3]
            key = (frame[kind]["geometry"], key, side)
            visible.add(key)
            if kind == "fpv":
                points[:, :2] *= math.tan(vfov / 2) / math.tan(
                    (frame["fpv_projection"] or vfov) / 2
                )
            if key not in objects:
                obj = make_object(key, points, faces, uv, tex, kind, side)
                objects[key] = obj
                set_visibility(obj, True, 0)
                if len(sequence) > 1:
                    obj.shape_key_add(name="Basis")
                    obj.data.shape_keys.use_relative = False
            obj = objects[key]
            if key not in last_visible:
                set_visibility(obj, False, n)
            if len(sequence) > 1:
                if key in last_points and np.array_equal(points, last_points[key]):
                    last_sample[key] = n
                    continue
                keys = obj.data.shape_keys
                if key in last_sample:
                    keys.keyframe_insert(data_path="eval_time", frame=last_sample[key])
                last_points[key] = points
                last_sample[key] = n
                pose = obj.shape_key_add(name=f"Tick {frame['tick']}")
                pose.data.foreach_set("co", points.astype("f").ravel())
                pose.interpolation = "KEY_LINEAR"
                keys = obj.data.shape_keys
                keys.eval_time = pose.frame
                keys.keyframe_insert(data_path="eval_time", frame=n)
    for key in last_visible - visible:
        set_visibility(objects[key], True, n)
    last_visible = visible
for action in bpy.data.actions:
    for layer in action.layers:
        for strip in layer.strips:
            for bag in strip.channelbags:
                for curve in bag.fcurves:
                    for key in curve.keyframe_points:
                        key.interpolation = (
                            "CONSTANT"
                            if curve.data_path in ("hide_render", "hide_viewport", '["iw4l_world"]')
                            else "LINEAR"
                        )
scene.frame_end = n
scene.render.fps = frame.get("fps", 20)
scene.frame_set(1)
scene.world = bpy.data.worlds.new("Daylight")
scene.world.use_nodes = True
bg = scene.world.node_tree.nodes.get("Background")
bg.inputs["Color"].default_value = (0.53, 0.71, 1, 1)
bg.inputs["Strength"].default_value = 0.65
for mat in bpy.data.materials:
    if not mat.node_tree:
        continue
    nodes = mat.node_tree.nodes
    bs = next((x for x in nodes if x.type == "BSDF_PRINCIPLED"), None)
    tex = next((x for x in nodes if x.type == "TEX_IMAGE"), None)
    if bs and tex:
        mat.node_tree.links.new(tex.outputs["Color"], bs.inputs["Base Color"])
        iw = mat.get("iw4l", {})
        # glTF imports BLEND with texture alpha multiplied by COLOR_0 alpha.
        # Keep that network while replacing the baked RGB lighting above.
        if not iw.get("vertex_blend") and any(
            s in mat.name.lower()
            for s in ["_dec", "brokenglass", "broken_glass", "decal", "debris_ash"]
        ):
            mat.node_tree.links.new(tex.outputs["Alpha"], bs.inputs["Alpha"])
    if any(tag in mat.name.lower() for tag in ("glass_plain_trans", "com_glass_clear")):
        clear = nodes.new("ShaderNodeBsdfTransparent")
        gloss = nodes.new("ShaderNodeBsdfGlossy")
        gloss.inputs["Roughness"].default_value = 0.06
        mix = nodes.new("ShaderNodeMixShader")
        mix.inputs[0].default_value = 0.015
        links = mat.node_tree.links
        links.new(clear.outputs[0], mix.inputs[1])
        links.new(gloss.outputs[0], mix.inputs[2])
        out = next(n for n in nodes if n.type == "OUTPUT_MATERIAL")
        links.new(mix.outputs[0], out.inputs["Surface"])
from foliage_finish import install_foliage

foliage_names = {
    material["name"]
    for path in map_paths
    for material in document(path).get("materials", [])
    if material.get("extras", {}).get("iw4l", {}).get("coverage_inferred")
    == "foliage texture alpha"
}
if foliage_names:
    print("Foliage materials and moving objects:", install_foliage(foliage_names))

from material_culling import apply_camera_culling

for material in bpy.data.materials:
    apply_multiply_decal(material)
    apply_camera_culling(material)

from world_lights import install

zone = zones[0]
if layout:
    gate = build_portal(layout, cam)
    for side in range(2):
        for mat in world_mats[side]:
            restrict(mat, gate, side)
        zone = zones[side]
        before = set(bpy.data.objects)
        install(scene, zone, root)
        bpy.context.view_layer.update()
        for obj in set(bpy.data.objects) - before:
            obj.matrix_world = (
                Matrix(
                    (
                        (fold if side == 1 else np.eye(4))
                        @ placement(layout["placements"][side])
                    ).tolist()
                )
                @ obj.matrix_world
            )
            if obj.type == "LIGHT" and obj.data.type == "SUN":
                driver = obj.driver_add("hide_render").driver
                driver.expression = f"world != {side}"
                var = driver.variables.new()
                var.name = "world"
                var.targets[0].id = cam
                var.targets[0].data_path = '["iw4l_world"]'
elif not install(scene, zone, root):
    bpy.ops.object.light_add(type="SUN", rotation=(0.55, -0.7, -0.3))
    bpy.context.object.data.energy = 3
bpy.ops.object.light_add(type="AREA")
fill = bpy.context.object
fill.parent = cam
fill.location = (-0.65, 0.25, 0.2)
fill.rotation_euler = (0, 0, 0)
fill.data.energy = 48
fill.data.color = (1, 0.92, 0.79)
fill.data.shape = "DISK"
fill.data.size = 1.6
scene.render.engine = "CYCLES"
scene.cycles.samples = int(os.environ.get("IW4L_FILM_SAMPLES", "12"))
scene.cycles.transparent_max_bounces = 32
scene.cycles.use_denoising = True
scene.render.resolution_x = int(os.environ["IW4L_FILM_WIDTH"])
scene.render.resolution_y = int(os.environ["IW4L_FILM_HEIGHT"])
scene.render.use_persistent_data = True
scene.cycles.use_adaptive_sampling = True
scene.cycles.adaptive_threshold = 0.055
scene.render.resolution_percentage = int(os.environ.get("IW4L_FILM_PERCENT", "100"))
scene.render.filepath = "//frames/film-" if output.suffix == ".blend" else str(output)
if output.suffix == ".blend":
    for screen in bpy.data.screens:
        for area in screen.areas:
            if area.type == "VIEW_3D":
                area.spaces.active.region_3d.view_perspective = "CAMERA"
    bpy.ops.file.pack_all()
    bpy.ops.wm.save_as_mainfile(filepath=str(output))
else:
    bpy.ops.render.render(write_still=True)
