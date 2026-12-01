"""Store the source color map as a packed sRGB PNG in the Blender document."""

import bpy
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


def load_color(path):
    data = path.read_bytes()
    w, h = struct.unpack("<II", data[:8])
    assert len(data) == 8 + w * h * 4, (path, w, h, len(data))
    rows = b"".join(
        b"\x00" + data[8 + y * w * 4 : 8 + (y + 1) * w * 4] for y in range(h)
    )
    header = struct.pack(">IIBBBBB", w, h, 8, 6, 0, 0, 0)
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
        image.pack()
        image.filepath = "//textures/" + path.name + ".png"
    return image
