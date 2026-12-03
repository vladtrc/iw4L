"""Reconstruct IW4L's HUD from its black and white passes in linear light."""

import subprocess

import numpy as np
from PIL import Image

values = np.arange(256, dtype=np.float32) / 255
LINEAR = np.where(values <= 0.04045, values / 12.92, ((values + 0.055) / 1.055) ** 2.4)


def composite(base, black, white):
    foreground = LINEAR[np.asarray(black.convert("RGB"))]
    transmission = np.clip(LINEAR[np.asarray(white.convert("RGB"))] - foreground, 0, 1)

    def resize(image):
        if black.size == base.size:
            return image
        return np.stack(
            [
                np.asarray(
                    Image.fromarray(channel).resize(
                        base.size, Image.Resampling.BILINEAR
                    )
                )
                for channel in image.transpose(2, 0, 1)
            ],
            axis=-1,
        )

    blended = resize(foreground) + LINEAR[np.asarray(base.convert("RGB"))] * resize(
        transmission
    )
    rgb = np.where(
        blended <= 0.0031308, 12.92 * blended, 1.055 * blended ** (1 / 2.4) - 0.055
    )
    return np.uint8(np.clip(rgb * 255 + 0.5, 0, 255))


def h264_encoder():
    encoders = subprocess.check_output(
        ["ffmpeg", "-hide_banner", "-encoders"], text=True
    )
    for codec in ("libx264", "libopenh264"):
        if codec in encoders:
            return codec
    raise ValueError("FFmpeg needs libx264 or libopenh264 to encode the Blender movie")


def composite_movie(
    work, frames, source, output, count, fps, width, height, codec=None, *, crf=None, native_hud=False
):
    if codec is None:
        codec = h264_encoder()
    if crf is not None and codec != "libx264":
        raise ValueError("Constant quality encoding requires libx264")
    quality_args = ["-b:v", "10M"] if crf is None else ["-crf", str(crf)]
    command = [
        "ffmpeg",
        "-hide_banner",
        "-loglevel",
        "error",
        "-f",
        "rawvideo",
        "-pix_fmt",
        "rgb24",
        "-s",
        f"{width}x{height}",
        "-framerate",
        str(fps),
        "-i",
        "-",
        "-i",
        source,
        "-map",
        "0:v",
        "-map",
        "1:a:0",
        "-t",
        str(count / fps),
        "-c:v",
        codec,
        *quality_args,
        "-pix_fmt",
        "yuv420p",
        "-c:a",
        "copy",
        "-movflags",
        "+faststart",
        output,
    ]
    with subprocess.Popen(command, stdin=subprocess.PIPE) as encoder:
        for index in range(count):
            plate = f"plate-{index:07d}.png"
            with (
                Image.open(frames / f"film-{index + 1:04d}.png") as base,
                Image.open(work / "black" / plate) as black,
                Image.open(work / "white" / plate) as white,
            ):
                if base.size != (width, height) or black.size != white.size:
                    raise ValueError(
                        f"Unexpected image dimensions at film frame {index}"
                    )
                if native_hud and black.size != base.size:
                    raise ValueError(f"HUD is {black.size}, expected {base.size} at frame {index}")
                encoder.stdin.write(composite(base, black, white).tobytes())
        encoder.stdin.close()
        if encoder.wait():
            raise RuntimeError("FFmpeg failed to encode the composite")
