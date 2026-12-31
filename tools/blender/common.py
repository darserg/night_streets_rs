"""Общее для скриптов Blender: материалы, запись .nsm, помощники bmesh.

Координаты игры (x вправо, y вверх, z вперёд) -> Blender (x, z, y).
Цвет вершины хранится в материале Blender: имя "m<mat>_t<tint>_<rrggbb>".
"""
import math
import struct
import zlib

import bpy  # должен импортироваться раньше bmesh/mathutils

import bmesh
import numpy as np
from mathutils import Matrix, Vector

PAINT, GLASS, PLASTIC, TIRE, RIM, EMIT, METAL, CONCRETE, FOLIAGE = range(9)
FIXED, BODY, RIMC, GLOW, WINDOW = range(5)


def reset():
    bpy.ops.wm.read_factory_settings(use_empty=True)


def material(m, color, tint=FIXED):
    """color - линейная тройка 0..2 (как в игре, без гаммы)."""
    r, g, b = (max(0, min(255, int(round(c * 127.5)))) for c in color)
    name = f"m{m}_t{tint}_{r:02x}{g:02x}{b:02x}"
    mat = bpy.data.materials.get(name)
    if mat:
        return mat
    mat = bpy.data.materials.new(name)
    mat.use_nodes = True
    base = [color[0], color[1], color[2]]
    if tint == BODY:
        base = [c * t for c, t in zip(base, (0.55, 0.03, 0.03))]
    if tint == RIMC:
        base = [c * 0.65 for c in base]
    if tint == WINDOW:
        base = [c * 1.0 for c in base]
    lin = [max(0.0, min(1.0, c)) ** 2.2 for c in base]
    p = mat.node_tree.nodes["Principled BSDF"]
    p.inputs["Base Color"].default_value = (*lin, 1)
    # те же значения, что в src/shaders.rs
    rough = {PAINT: 0.38, GLASS: 0.06, PLASTIC: 0.52, TIRE: 0.86, RIM: 0.26, EMIT: 0.5, METAL: 0.42, CONCRETE: 0.82, FOLIAGE: 0.68}[m]
    p.inputs["Roughness"].default_value = rough
    p.inputs["Metallic"].default_value = {RIM: 1.0, METAL: 0.85, PAINT: 0.55}.get(m, 0.0)
    p.inputs["Coat Weight"].default_value = 1.0 if m == PAINT else 0.0
    p.inputs["Coat Roughness"].default_value = 0.08
    if m == EMIT:
        p.inputs["Emission Color"].default_value = (*lin, 1)
        p.inputs["Emission Strength"].default_value = 3.0
    return mat


def obj_from_bm(name, bm, mats):
    me = bpy.data.meshes.new(name)
    bm.to_mesh(me)
    bm.free()
    for m in mats:
        me.materials.append(m)
    ob = bpy.data.objects.new(name, me)
    bpy.context.scene.collection.objects.link(ob)
    return ob


def shade(ob, angle=40.0):
    """Гладкое затенение с жёсткими рёбрами круче `angle`."""
    me = ob.data
    bm = bmesh.new()
    bm.from_mesh(me)
    for f in bm.faces:
        f.smooth = True
    lim = math.radians(angle)
    for e in bm.edges:
        e.smooth = len(e.link_faces) == 2 and e.calc_face_angle(0) < lim
    bm.to_mesh(me)
    bm.free()


def modifier(ob, kind, **kw):
    mod = ob.modifiers.new(kind, kind)
    for k, v in kw.items():
        setattr(mod, k, v)
    return mod


def box(name, center, size, mat, bevel=0.0, segments=3):
    bm = bmesh.new()
    bmesh.ops.create_cube(bm, size=1.0)
    bmesh.ops.scale(bm, vec=size, verts=bm.verts)
    bmesh.ops.translate(bm, vec=center, verts=bm.verts)
    ob = obj_from_bm(name, bm, [mat])
    if bevel > 0:
        modifier(ob, "BEVEL", width=min(bevel, min(size) * 0.3), segments=segments)
        shade(ob, 50)
    return ob


def cylinder(name, p0, p1, r0, mat, r1=None, seg=24, bevel=0.0):
    p0, p1 = Vector(p0), Vector(p1)
    d = p1 - p0
    bm = bmesh.new()
    bmesh.ops.create_cone(bm, cap_ends=True, segments=seg, radius1=r0, radius2=r0 if r1 is None else r1, depth=d.length)
    rot = Vector((0, 0, 1)).rotation_difference(d.normalized()).to_matrix().to_4x4()
    bmesh.ops.transform(bm, matrix=Matrix.Translation((p0 + p1) / 2) @ rot, verts=bm.verts)
    ob = obj_from_bm(name, bm, [mat])
    if bevel > 0:
        modifier(ob, "BEVEL", width=bevel, segments=2, limit_method="ANGLE")
    shade(ob, 45)
    return ob


def collect(objects):
    """Все объекты группы -> (вершины structured array, индексы) в координатах игры."""
    deps = bpy.context.evaluated_depsgraph_get()
    dtype = np.dtype([("p", "<f4", 3), ("n", "i1", 3), ("m", "u1"), ("c", "u1", 3), ("t", "u1")])
    parts = []
    for ob in objects:
        ev = ob.evaluated_get(deps)
        me = ev.to_mesh()
        me.calc_loop_triangles()
        nt = len(me.loop_triangles)
        if nt:
            vi = np.empty(nt * 3, np.int32)
            li = np.empty(nt * 3, np.int32)
            mi = np.empty(nt, np.int32)
            me.loop_triangles.foreach_get("vertices", vi)
            me.loop_triangles.foreach_get("loops", li)
            me.loop_triangles.foreach_get("material_index", mi)
            co = np.empty(len(me.vertices) * 3, np.float32)
            me.vertices.foreach_get("co", co)
            co = co.reshape(-1, 3)
            cn = np.empty(len(me.loops) * 3, np.float32)
            me.corner_normals.foreach_get("vector", cn)
            cn = cn.reshape(-1, 3)
            mw = np.array(ob.matrix_world, np.float32)
            pos = co[vi] @ mw[:3, :3].T + mw[:3, 3]
            nor = cn[li] @ np.linalg.inv(mw[:3, :3]).astype(np.float32)
            nor /= np.maximum(np.linalg.norm(nor, axis=1, keepdims=True), 1e-9)
            info = []
            for slot in me.materials:
                m, t, c = slot.name.split(".")[0].split("_")
                info.append((int(m[1:]), int(t[1:]), [int(c[k:k + 2], 16) for k in (0, 2, 4)]))
            v = np.zeros(nt * 3, dtype)
            v["p"] = pos[:, [0, 2, 1]]
            v["n"] = np.round(nor[:, [0, 2, 1]] * 127)
            mi3 = np.repeat(mi, 3)
            v["m"] = np.array([i[0] for i in info], np.uint8)[mi3]
            v["t"] = np.array([i[1] for i in info], np.uint8)[mi3]
            v["c"] = np.array([i[2] for i in info], np.uint8)[mi3]
            parts.append(v)
        ev.to_mesh_clear()
    if not parts:
        return np.zeros(0, dtype), np.zeros(0, np.uint32)
    soup = np.concatenate(parts)
    verts, index = np.unique(soup.view("V20"), return_inverse=True)
    return verts.view(dtype), index.astype("<u4").ravel()


def write_nsm(path, groups):
    """groups: {имя: (verts, idx)}"""
    out = [struct.pack("<I", len(groups))]
    for name, (v, i) in groups.items():
        b = name.encode()
        out += [struct.pack("<I", len(b)), b, struct.pack("<II", len(v), len(i)), v.tobytes(), i.tobytes()]
    with open(path, "wb") as f:
        f.write(zlib.compress(b"".join(out), 9))
