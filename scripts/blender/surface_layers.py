"""Give coincident IW material layers a deterministic order in Cycles."""

import numpy as np


def apply_multiply_decal(material):
    """Transmit the underlying wall color through the game's RGB multiply layer."""
    settings = material.get("iw4l", {})
    mode = settings.get("draw_mode")
    inferred = settings.get("technique_set", "").endswith("_unlit_multiply_lin")
    if mode != "Some(Multiply)" and not (mode == "None" and inferred):
        return False
    tree = material.node_tree
    if tree is None:
        return False
    shader = next((node for node in tree.nodes if node.type == "BSDF_PRINCIPLED"), None)
    if shader is None or not shader.inputs["Base Color"].is_linked:
        return False
    targets = [link.to_socket for link in shader.outputs["BSDF"].links]
    if not targets:
        return False
    # IW uses destination RGB * source RGB. The stain textures can be fully
    # opaque in alpha, with white RGB transmitting the entire wall color.
    tint = shader.inputs["Base Color"].links[0].from_socket
    transmission = tree.nodes.new("ShaderNodeBsdfTransparent")
    transmission.label = "IW multiply decal"
    tree.links.new(tint, transmission.inputs["Color"])
    for target in targets:
        tree.links.new(transmission.outputs[0], target)
    return True


def separate_layers(obj):
    mesh = obj.data
    coords = np.empty((len(mesh.vertices), 3), "f")
    mesh.vertices.foreach_get("co", coords.ravel())
    normals = np.empty_like(coords)
    mesh.vertices.foreach_get("normal", normals.ravel())
    ids = np.empty(len(mesh.loops), "i")
    mesh.loops.foreach_get("vertex_index", ids)
    counts = np.empty(len(mesh.polygons), "i")
    mesh.polygons.foreach_get("loop_total", counts)
    mats = np.empty_like(counts)
    mesh.polygons.foreach_get("material_index", mats)
    tags = [s.name.lower() for s in obj.material_slots]
    # glTF primitives have independent vertex buffers per material. Offset a whole
    # primitive, preserving matching edges on triangles with different UVs.
    overlay_names = ("dec", "stain", "grime", "bullet_hole", "blend", "panel_rectangle")
    overlay = [any(token in name for token in overlay_names) for name in tags]
    order = sorted(range(len(tags)), key=lambda index: (overlay[index], tags[index]))
    bias = np.zeros(len(tags))
    for rank, index in enumerate(order):
        bias[index] = rank * 0.000002 + (0.0006 if overlay[index] else 0)
    byvert = np.zeros(len(coords))
    np.maximum.at(byvert, ids, np.repeat(bias[mats], counts))
    coords += normals * byvert[:, None]
    mesh.vertices.foreach_set("co", coords.ravel())
    mesh.update()
