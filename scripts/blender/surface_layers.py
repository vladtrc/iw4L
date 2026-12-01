"""Give coincident IW material layers a deterministic order in Cycles."""

import numpy as np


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
