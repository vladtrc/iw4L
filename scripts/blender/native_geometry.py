"""Decode the packed draw submission with the same four-weight skinning equation as IW4L."""

import json
import numpy as np
from functools import lru_cache


@lru_cache(maxsize=256)
def document(path):
    return json.loads(path.read_bytes())


@lru_cache(maxsize=200)
def shape(path):
    v = np.fromfile(path, dtype="<u4").reshape(-1, 16)
    pos = v[:, :3].view("<f4")
    uv = v[:, 5].copy().view("<f2").reshape(-1, 2)[:, ::-1].astype(float)
    uv[:, 1] = 1 - uv[:, 1]
    return (
        np.column_stack([pos, np.ones(len(pos), dtype="f4")]),
        v[:, 8:12],
        v[:, 12:16].view("<f4"),
        uv,
    )


def matrix(m):
    return np.array(m, dtype="f4").T


def apply(mat, vertices):
    return vertices @ mat[:3, :3].T + mat[:3, 3]


def skin(directory, packet):
    count = max(
        j["dest"] + len(shape(directory / j["shape"])[0]) for j in packet["jobs"]
    )
    pos = np.zeros((count, 3), dtype="f4")
    uv = np.zeros((count, 2), dtype="f4")
    for j in packet["jobs"]:
        p, b, w, t = shape(directory / j["shape"])
        palette = np.array(j["bones"], dtype="f4").transpose(0, 2, 1)[:, :3, :]
        for start, count, rigid in j["ranges"]:
            sel = slice(start, start + count)
            dst = slice(j["dest"] + start, j["dest"] + start + count)
            bones = b[sel]
            weights = w[sel].copy()
            points = p[sel]
            live = bones[:, 0] != 0xFFFFFFFF
            if rigid:
                weights[:, 1:] = 0
            weights[:, 0] = 1 - weights[:, 1:].sum(axis=1)
            final = np.zeros((len(points), 3), dtype="f4")
            for k in range(4):
                valid = live if k == 0 else live & (weights[:, k] > 0)
                final[valid] += weights[valid, k, None] * np.einsum(
                    "ijk,ik->ij", palette[bones[valid, k]], points[valid]
                )
            raw = (~live) | ((final == 0).all(axis=1) & (w[sel, 0] != 0))
            final[raw] = points[raw, :3]
            pos[dst] = final + np.array(j["offset"])
            uv[dst] = t[sel]
    return pos, uv


@lru_cache(maxsize=None)
def material_file(work, tag):
    for library in sorted(work.glob("material-library-*")):
        path = library / tag
        if path.is_file():
            return str(path)
    return "@material:" + tag


def geom(directory, frame, kind):
    packet = frame.get(kind)
    if not packet or not packet["draws"]:
        return
    top = document(directory / (packet["geometry"] + ".json"))
    pos, uv = (
        rigid_vertices(directory, packet)
        if kind in ("items", "missiles")
        else skin(directory, packet)
    )
    idx = np.array(top["indices"], dtype="i4")
    for surface, material, *extra in packet["draws"]:
        start, n = top["ranges"][surface]
        tri = idx[start : start + n].reshape(-1, 3)[:, [0, 2, 1]]
        if not len(tri):
            continue
        used, local = np.unique(tri.ravel(), return_inverse=True)
        transform = (
            matrix(extra[0])
            if extra
            else np.linalg.inv(matrix(frame["camera"])) @ matrix(frame["fpv_placement"])
        )
        tex = top["textures"][material]
        tag = top["materials"][material]
        if tex is None and tag:
            tex = material_file(directory.parent.parent, tag)
        yield (
            (kind, surface, material, extra[-1] if extra else 0),
            apply(transform, pos[used]) * 0.0254,
            uv[used],
            local.reshape(-1, 3),
            tex,
        )


def rigid_vertices(directory, packet):
    p = directory / (packet["geometry"].rstrip("-") + ".verts")
    a = np.fromfile(p, dtype="<f4").reshape(-1, 12)
    return a[:, :3], np.column_stack([a[:, 10], 1 - a[:, 11]])
