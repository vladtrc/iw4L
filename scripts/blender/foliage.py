"""Recover cutout coverage from authored alpha masks when the source coverage is unknown."""
import re
from pathlib import Path


def recover_cutouts(gltf, directory):
    from PIL import Image

    changed = []
    cache = {}
    for material in gltf.get("materials", []):
        metadata = material.get("extras", {}).get("iw4l", {})
        name = material.get("name", "").lower()
        technique = metadata.get("technique_set", "").lower()
        vegetation = re.search(r"foliage|palm|bush|shrub|leaf|leaves|fern|hedge|grass|canopy", name + " " + technique)
        masked = name.endswith("_masked")
        if not (vegetation or masked) or re.search(r"ground|terrain|dirt|bark|trunk|gobo", name):
            continue
        if metadata.get("coverage_exact") is not False or material.get("alphaMode", "OPAQUE") != "OPAQUE":
            continue
        base = material.get("pbrMetallicRoughness", {}).get("baseColorTexture")
        if not base:
            continue
        texture = gltf["textures"][base["index"]]
        uri = gltf["images"][texture["source"]].get("uri")
        if not uri or uri.startswith("data:"):
            continue
        if uri not in cache:
            with Image.open(Path(directory) / uri) as image:
                histogram = image.convert("RGBA").getchannel("A").histogram()
                total = sum(histogram)
                cache[uri] = sum(histogram[:64]) > total * .05 and sum(histogram[192:]) > total * .01
        if not cache[uri]:
            continue
        material.update(alphaMode="MASK", alphaCutoff=.5)
        if vegetation:
            material["doubleSided"] = True
        metadata["coverage_inferred"] = "foliage texture alpha" if vegetation else "masked texture alpha"
        changed.append(material["name"])
    return changed
