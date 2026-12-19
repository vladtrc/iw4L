"""Apply foliage coverage and animated wind to an already imported scene."""
import zlib

import bpy


def install_foliage(material_names):
    foliage = set()
    for material in bpy.data.materials:
        source_name = material.get("iw4l", {}).get("source_name", material.name)
        if source_name not in material_names or not material.node_tree:
            continue
        nodes = material.node_tree.nodes
        shader = next((n for n in nodes if n.type == "BSDF_PRINCIPLED"), None)
        image = next((n for n in nodes if n.type == "TEX_IMAGE"), None)
        if shader is None or image is None:
            continue
        threshold = nodes.new("ShaderNodeMath")
        threshold.operation = "GREATER_THAN"
        threshold.inputs[1].default_value = .5
        links = material.node_tree.links
        links.new(image.outputs["Alpha"], threshold.inputs[0])
        links.new(threshold.outputs[0], shader.inputs["Alpha"])
        material.use_backface_culling = False
        foliage.add(material)

    # A small travelling noise field provides continuous motion without
    # moving trunks or other opaque parts of mixed-material objects.
    empty = bpy.data.objects.new("Wind field", None)
    bpy.context.scene.collection.objects.link(empty)
    empty.driver_add("location", 0).driver.expression = "frame / 55"
    empty.driver_add("location", 1).driver.expression = "frame / 110"
    noise = bpy.data.textures.new("Wind gusts", type="CLOUDS")
    noise.noise_scale = .9
    count = 0
    for obj in list(bpy.context.scene.objects):
        if obj.type != "MESH" or not obj.data.vertices:
            continue
        slots = {i for i, slot in enumerate(obj.material_slots) if slot.material in foliage}
        if not slots:
            continue
        # Grass clumps pivot around their planted roots. Keep their meshes
        # instanced so Cycles can reuse the same acceleration structure.
        if len(slots) == len(obj.material_slots) and "grass" in obj.name.lower():
            phase = zlib.crc32(obj.name.encode()) % 997 / 159
            if obj.rotation_mode == "QUATERNION":
                rotation = obj.rotation_quaternion.to_euler()
                obj.rotation_mode = "XYZ"
                obj.rotation_euler = rotation
            for axis, amplitude, speed in ((0, .018, .118), (1, .011, .147)):
                curve = obj.driver_add("delta_rotation_euler", axis)
                curve.driver.expression = f"{amplitude}*sin({speed}*frame+{phase:.3f})"
            count += 1
            continue
        verts = {v for p in obj.data.polygons if p.material_index in slots for v in p.vertices}
        if not verts:
            continue
        if obj.data.users > 1:
            obj.data = obj.data.copy()
        group = obj.vertex_groups.new(name="Wind foliage")
        group.add(list(verts), 1, "REPLACE")
        modifier = obj.modifiers.new("Wind gusts", "DISPLACE")
        modifier.texture = noise
        modifier.texture_coords = "OBJECT"
        modifier.texture_coords_object = empty
        modifier.vertex_group = group.name
        modifier.strength = .035
        modifier.mid_level = .5
        count += 1
    return len(foliage), count
