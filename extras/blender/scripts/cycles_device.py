"""Prefer an available Cycles accelerator; CPU is also supported."""

import bpy

prefs = bpy.context.preferences.addons["cycles"].preferences
for backend in ("OPTIX", "CUDA", "HIP", "METAL", "ONEAPI"):
    try:
        prefs.compute_device_type = backend
        prefs.refresh_devices()
    except (TypeError, RuntimeError):
        continue
    if any(device.type == backend for device in prefs.devices):
        for device in prefs.devices:
            device.use = device.type == backend
        bpy.context.scene.cycles.device = "GPU"
        break
