"""Store the source color map as a packed sRGB PNG in the Blender document."""

import bpy
import numpy as np
import struct
import zlib
import tempfile


def chunk(tag, data):
    return (
        struct.pack(">I", len(data))
        + tag
        + data
        + struct.pack(">I", zlib.crc32(tag + data) & 0xFFFFFFFF)
    )


def load_color(path, *, opaque=False, non_color=False):
    data = path.read_bytes()
    w, h = struct.unpack("<II", data[:8])
    assert len(data) == 8 + w * h * 4, (path, w, h, len(data))
    pixels = np.frombuffer(data, np.uint8, offset=8).reshape(h, w, 4)
    if opaque:
        # The fourth channel on solid viewmodels is an independent game mask.
        # Passing it as PNG opacity discards the RGB of fully masked texels.
        pixels = pixels[:, :, :3]
    rows = b"".join(b"\x00" + row.tobytes() for row in pixels)
    header = struct.pack(">IIBBBBB", w, h, 8, 2 if opaque else 6, 0, 0, 0)
    png = (
        b"\x89PNG\r\n\x1a\n"
        + chunk(b"IHDR", header)
        + chunk(b"IDAT", zlib.compress(rows, 2))
        + chunk(b"IEND", b"")
    )
    with tempfile.NamedTemporaryFile(suffix=".png") as temp:
        temp.write(png)
        temp.flush()
        image = bpy.data.images.load(temp.name, check_existing=False)
        image.name = path.name
        if non_color:
            image.colorspace_settings.name = "Non-Color"
        image.pack()
        image.filepath = "//textures/" + path.name + ".png"
    return image
