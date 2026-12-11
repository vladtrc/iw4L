"""Use the recorded doorway aperture for Cycles camera visibility between the two map collections."""

import bpy
import numpy as np
from mathutils import Vector
from portal_camera import corners


def build(layout, cam):
    tree = bpy.data.node_groups.new("IW4L doorway visibility", "ShaderNodeTree")
    for slot in ["Paris", "Express"]:
        tree.interface.new_socket(
            name=slot, in_out="OUTPUT", socket_type="NodeSocketFloat"
        )
    nodes = tree.nodes
    links = tree.links

    def connect(value, target):
        if isinstance(value, bpy.types.NodeSocket):
            links.new(value, target)
        else:
            target.default_value = value

    def math_node(op, a, b):
        n = nodes.new("ShaderNodeMath")
        n.operation = op
        connect(a, n.inputs[0])
        connect(b, n.inputs[1])
        return n.outputs[0]

    def vec(op, a, b):
        n = nodes.new("ShaderNodeVectorMath")
        n.operation = op
        connect(a, n.inputs[0])
        connect(b, n.inputs["Scale"] if op == "SCALE" else n.inputs[1])
        return n.outputs["Value" if op == "DOT_PRODUCT" else "Vector"]

    quad = corners(layout, 0)
    base = (quad[0] + quad[1]) / 2
    dx = quad[1] - quad[0]
    dz = quad[3] - quad[0]
    width = np.linalg.norm(dx)
    height = np.linalg.norm(dz)
    right = Vector(dx / width)
    up = Vector(dz / height)
    normal = right.cross(up)
    camera = nodes.new("ShaderNodeVectorTransform")
    camera.vector_type = "POINT"
    camera.convert_from = "CAMERA"
    camera.convert_to = "WORLD"
    camera.inputs["Vector"].default_value = (0, 0, 0)
    position = nodes.new("ShaderNodeNewGeometry").outputs["Position"]
    eye = camera.outputs["Vector"]
    ray = vec("SUBTRACT", position, eye)
    relative = vec("SUBTRACT", eye, Vector(base))
    numerator = vec("DOT_PRODUCT", relative, -normal)
    denominator = vec("DOT_PRODUCT", ray, normal)
    active = nodes.new("ShaderNodeValue")
    active.label = "Recorded physical world"
    curve = active.outputs[0].driver_add("default_value")
    driver = curve.driver
    driver.type = "AVERAGE"
    var = driver.variables.new()
    var.name = "world"
    var.targets[0].id = cam
    var.targets[0].data_path = '["iw4l_world"]'
    # At contact, head bob can put successive eyes on opposite sides of the
    # mathematical plane. Anchor the ray origin to its recorded physical world.
    near = math_node("LESS_THAN", math_node("ABSOLUTE", numerator, 0), 0.0254)
    side = math_node("SUBTRACT", math_node("MULTIPLY", active.outputs[0], 2), 1)
    anchored = math_node("MULTIPLY", side, 0.0008)
    numerator = math_node(
        "ADD",
        math_node("MULTIPLY", numerator, math_node("SUBTRACT", 1, near)),
        math_node("MULTIPLY", near, anchored),
    )
    t = math_node("DIVIDE", numerator, denominator)
    intersection = vec("ADD", relative, vec("SCALE", ray, t))
    u = vec("DOT_PRODUCT", intersection, right)
    z = vec("DOT_PRODUCT", intersection, up)
    tests = [
        math_node("GREATER_THAN", t, 0),
        math_node("LESS_THAN", t, 1),
        math_node("GREATER_THAN", u, -width / 2),
        math_node("LESS_THAN", u, width / 2),
        math_node("GREATER_THAN", z, 0),
        math_node("LESS_THAN", z, height),
    ]
    through = tests[0]
    for condition in tests[1:]:
        through = math_node("MULTIPLY", through, condition)
    # Boolean difference is XOR for the two possible world identifiers.
    delta = math_node("SUBTRACT", active.outputs[0], through)
    b = math_node("ABSOLUTE", delta, 0)
    a = math_node("SUBTRACT", 1, b)
    out = nodes.new("NodeGroupOutput")
    links.new(a, out.inputs[0])
    links.new(b, out.inputs[1])
    return tree


def restrict(material, tree, world):
    if material.get("iw4l_portal_world") == world:
        return
    material["iw4l_portal_world"] = world
    graph = material.node_tree
    if graph is None:
        return
    nodes = graph.nodes
    links = graph.links
    out = next(
        (x for x in nodes if x.type == "OUTPUT_MATERIAL" and x.is_active_output), None
    )
    if not out or not out.inputs["Surface"].links:
        return
    original = out.inputs["Surface"].links[0].from_socket
    group = nodes.new("ShaderNodeGroup")
    group.node_tree = tree
    mix = nodes.new("ShaderNodeMixShader")
    links.new(group.outputs[world], mix.inputs[0])
    links.new(nodes.new("ShaderNodeBsdfTransparent").outputs[0], mix.inputs[1])
    links.new(original, mix.inputs[2])
    links.new(mix.outputs[0], out.inputs["Surface"])
