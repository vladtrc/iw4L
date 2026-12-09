"""Use the recorded game material's cull mode for Cycles camera rays."""

def apply_camera_culling(material):
    settings = material.get("iw4l", {})
    cull = settings.get("cull") if settings.get("cull_exact") else None
    if cull not in ("Some(Back)", "Some(Front)") or not material.node_tree:
        return False

    tree = material.node_tree
    output = next((node for node in tree.nodes if node.type == "OUTPUT_MATERIAL" and node.is_active_output), None)
    if output is None or not output.inputs["Surface"].is_linked:
        return False
    surface = output.inputs["Surface"].links[0].from_socket
    geometry = tree.nodes.new("ShaderNodeNewGeometry")
    culled_side = geometry.outputs["Backfacing"]
    if cull == "Some(Front)":
        inverse = tree.nodes.new("ShaderNodeMath")
        inverse.operation = "SUBTRACT"
        inverse.inputs[0].default_value = 1
        tree.links.new(culled_side, inverse.inputs[1])
        culled_side = inverse.outputs[0]
    camera = tree.nodes.new("ShaderNodeLightPath")
    mask = tree.nodes.new("ShaderNodeMath")
    mask.operation = "MULTIPLY"
    tree.links.new(culled_side, mask.inputs[0])
    tree.links.new(camera.outputs["Is Camera Ray"], mask.inputs[1])
    transparent = tree.nodes.new("ShaderNodeBsdfTransparent")
    shader = tree.nodes.new("ShaderNodeMixShader")
    shader.label = "IW4L camera culling"
    tree.links.new(mask.outputs[0], shader.inputs[0])
    tree.links.new(surface, shader.inputs[1])
    tree.links.new(transparent.outputs[0], shader.inputs[2])
    tree.links.new(shader.outputs[0], output.inputs["Surface"])
    return True
