"""Модели из GLB -> `assets/<id>.nsm` + `assets/<id>.png` (атлас текстур).

    python tools/blender/import_models.py <папка с .glb> [id ...]

Папка - распакованный архив с моделями (подпапки не важны).
Группы в .nsm: body, lod, sp1, sp2, glow, wheel0..N. Префикс "t:" - вершины
по 28 байт (с UV и касательной). Нормали - в `assets/<id>_n.png`. Размеры, колёса и фары пишутся в src/cardata.rs.
"""
import glob
import json
import math
import os
import re
import struct
import sys
import zlib

import bpy
import numpy as np

ROOT = os.path.abspath(os.path.join(os.path.dirname(__file__), "..", ".."))
PAINT, GLASS, PLASTIC, TIRE, RIM, EMIT, METAL = range(7)
FIXED, BODY, RIMC, GLOW = range(4)

# id в игре: (файл, длина в метрах, перед модели смотрит в +Y)
CARS = {
    "focus": ("focus", 4.34, True),
    "cobalt": ("cobalt", 4.58, False),
    "gt3000": ("gt300", 4.60, False),
    "evo5": ("evo5", 4.35, False),
    "z350": ("z350", 4.31, False),
    "rx7": ("rx7", 4.28, False),
    "supra": ("supra", 4.52, False),
    "r34": ("r34", 4.60, False),
    "sedan": ("sedan", 4.50, False),
    "hatch": ("hatch", 3.90, True),
    "van": ("van", 5.00, False),
    "truck": ("truck", 8.00, False),
}

# Правила: (регэксп по "материал|объект", вид). Первое совпадение выигрывает.
# виды: drop paint glass plastic tire rim disc chrome metal head tail amber tex
RULES = {
    "focus": [("glass_ex.004|0004_glass", "drop"), ("glass", "glass"), ("body", "paint"), ("wheel", "rim"), ("tire", "tire"),
              ("rotor", "disc"), ("lights", "lamp"), ("chrom", "chrome")],
    "cobalt": [("BodyColour", "paint"), ("Rims", "rim"), ("Tire", "tire"), ("WindowGlass", "glass"), ("Chrome", "chrome"),
               ("Glass", "lamp")],
    "gt3000": [("glass_headlight|glass_taillight", "drop"), ("glass_window_tint", "drop"), ("glass_window", "glass"),
               ("paint_shader", "paint"), ("wheel_rim", "rim"), ("wheel_tire", "tire"), ("brake_rotor", "disc"),
               ("headlight", "head"), ("taillight", "tail"), ("chrome|exhaust", "chrome")],
    "evo5": [(r"man_|shadow|TexBlend|add_light", "drop"), (r"glass_glass", "glass"), (r"WH_Brake", "tex"), (r"_WH_", "rim"),
             (r"number_plate|punch", "tex"), (r"unref", "tex"), (r"", "paint")],
    "z350": [("LightGlassNormal", "drop"), ("LightGlass_Orange", "amber"), ("LightGlass_Red", "tail"), ("Glass_Window", "glass"),
             ("CarPaint|ZMIRROR", "paint"), ("Rim_Main|Rim_Secondary|RimBadge", "rim"), ("Rim_NoTint", "disc"), ("tyre", "tire"),
             ("rotor", "disc"), ("ZM_Light", "lamp"), ("Chrome", "chrome")],
    "rx7": [("HEADLIGHTGLASS|BRAKELIGHTGLASS", "drop"), ("WINDSHIELD", "glass"), ("CARSKIN", "paint"), ("MAGSILVER", "rim"),
            ("RUBBER_TIRE|PLAINNOTHING_TIRE", "tire"), ("BRAKEDISC", "disc"), ("HEADLIGHTREFLECTOR", "head"),
            (r"BRAKELIGHT_", "tail"), ("CHROME|ALUMINUM", "chrome")],
    "supra": [("carpaint", "paint"), ("wheel_metal", "rim"), ("rubber", "tire"), ("brake_disc", "disc"), (r"glass\.001", "glass"),
              ("glass", "split"), ("lights11", "head"), ("tail_lights", "tail"), ("chrome|misc_metal|reflect", "chrome")],
    "r34": [("light_glass", "drop"), ("red_glass", "tail"), ("orange_glass", "amber"), (r"windows|glass_surr", "glass"),
            ("Liv_Color|CarPaint_N|A_Livery", "paint"), ("TireBlur", "tire"), ("BrakeDisc", "disc"), (r"bbsM_", "rim"),
            ("Lighs", "lamp"), ("niquel|mirrors", "chrome")],
    "sedan": [(r"^INT_|Interior_Trans|G_Emiss|Glass_I", "drop"), ("CarPaint", "paint"), ("Honda_Civic.*Wheel", "tire"), (r"^wheel\|", "rim"), (r"Window\||glass_surr", "glass"),
              ("glass_light|^Light", "tex"), ("mirrors|EXT_Metal", "chrome")],
    "hatch": [("glass_ex", "split"), (r"Material\.017", "paint"), (r"Material\.025", "rim"), (r"Material\.026", "tire")],
    "van": [("", "paint")],
    "truck": [("wheelDISK", "rim"), ("wheelTIRE|wheelPROT", "tire"), ("wheelQUARTER", "tire")],
}

# вид -> (материал шейдера, окраска)
KIND = {
    "paint": (PAINT, FIXED), "glass": (GLASS, FIXED), "plastic": (PLASTIC, FIXED), "tire": (TIRE, FIXED),
    "rim": (RIM, RIMC), "disc": (METAL, FIXED), "chrome": (METAL, FIXED), "tex": (PLASTIC, FIXED),
    "lamp": (METAL, FIXED), "head": (EMIT, FIXED), "tail": (EMIT, FIXED), "amber": (EMIT, FIXED),
}
FLAT = {"head": (1.0, 0.96, 0.85), "tail": (0.75, 0.03, 0.02), "amber": (0.9, 0.42, 0.02), "glass": (0.05, 0.07, 0.09)}
WHEEL_KINDS = ("rim", "tire", "disc")
ATLAS = 2048

VTX = np.dtype([("p", "<f4", 3), ("n", "i1", 3), ("m", "u1"), ("c", "u1", 3), ("t", "u1"), ("uv", "<u2", 2)])
VTXT = np.dtype(VTX.descr + [("tg", "u1", 4)])


def srgb(c):
    return [max(0.0, min(1.0, x)) ** (1 / 2.2) for x in c]


# ------------------------------- чтение модели -------------------------------


def base_of(mat):
    """(картинка или None, цвет sRGB, есть ли вырез по альфе, карта нормалей или None)"""
    if not mat or not mat.node_tree:
        return None, (0.6, 0.6, 0.6), False, None
    b = next((n for n in mat.node_tree.nodes if n.type == "BSDF_PRINCIPLED"), None)
    if not b:
        return None, (0.6, 0.6, 0.6), False, None
    sock = b.inputs["Base Color"]

    def up(s):
        node = s.links[0].from_node
        if node.type == "TEX_IMAGE":
            return node.image
        for i in node.inputs:
            if i.is_linked:
                r = up(i)
                if r:
                    return r
        return None

    img = up(sock) if sock.is_linked else None
    ns = b.inputs["Normal"]
    normal = up(ns) if ns.is_linked else None
    return img, srgb(list(sock.default_value)[:3]), b.inputs["Alpha"].is_linked, normal


def read_scene(cid):
    """Треугольники модели: позиции (N,3,3), нормали, uv (N,3,2), номер слота."""
    rules = RULES[cid]
    slots, parts = {}, []
    deps = bpy.context.evaluated_depsgraph_get()
    for ob in bpy.context.scene.objects:
        if ob.type != "MESH" or re.search("shadow|Icosphere|Driver", ob.name):
            continue
        ev = ob.evaluated_get(deps)
        me = ev.to_mesh()
        me.calc_loop_triangles()
        n = len(me.loop_triangles)
        vi = np.empty(n * 3, np.int32)
        li = np.empty(n * 3, np.int32)
        mi = np.empty(n, np.int32)
        me.loop_triangles.foreach_get("vertices", vi)
        me.loop_triangles.foreach_get("loops", li)
        me.loop_triangles.foreach_get("material_index", mi)
        co = np.empty(len(me.vertices) * 3, np.float32)
        me.vertices.foreach_get("co", co)
        cn = np.empty(len(me.loops) * 3, np.float32)
        me.corner_normals.foreach_get("vector", cn)
        uv = np.zeros(len(me.loops) * 2, np.float32)
        if me.uv_layers:
            me.uv_layers[0].data.foreach_get("uv", uv)
        mw = np.array(ob.matrix_world, np.float64)
        pos = (co.reshape(-1, 3)[vi] @ mw[:3, :3].T + mw[:3, 3]).reshape(n, 3, 3)
        nor = (cn.reshape(-1, 3)[li] @ np.linalg.inv(mw[:3, :3])).reshape(n, 3, 3)
        uv = uv.reshape(-1, 2)[li].reshape(n, 3, 2)
        for k in range(len(me.materials) or 1):
            sel = mi == k if me.materials else np.ones(n, bool)
            if not sel.any():
                continue
            mat = me.materials[k] if me.materials else None
            mname = mat.name if mat else "-"
            key = f"{mname}|{ob.name}"
            kind = next((v for pat, v in rules if re.search(pat, key)), None)
            img, col, cut, normal = base_of(mat)
            cut = cut and cid != "truck"  # у грузовика альфа шин - не вырез
            if kind is None:
                kind = "tex" if img else ("chrome" if sum(col) > 1.6 else "plastic")
            if kind == "drop":
                continue
            sk = (mname, kind)
            if sk not in slots:
                slots[sk] = dict(kind=kind, normal=normal, img=img, col=col, cut=cut, name=mname)
            parts.append((pos[sel], nor[sel], uv[sel], sk, ob.name))
        ev.to_mesh_clear()
    return slots, parts


# ---------------------------------- атлас -----------------------------------

_pixels = {}


def pixels(img):
    if img.name not in _pixels:
        w, h = img.size
        a = np.empty(w * h * img.channels, np.float32)
        img.pixels.foreach_get(a)
        a = a.reshape(h, w, img.channels)
        if img.channels < 4:
            a = np.dstack([a[..., :3], np.ones((h, w), np.float32)])
        _pixels[img.name] = a
    return _pixels[img.name]


def resize(a, w, h):
    """Уменьшение усреднением блоков, увеличение - ближайшим соседом."""
    sh, sw = a.shape[:2]
    fy, fx = max(1, sh // h), max(1, sw // w)
    if fy > 1 or fx > 1:
        a = a[: sh // fy * fy, : sw // fx * fx].reshape(sh // fy, fy, sw // fx, fx, 4).mean((1, 3))
    sh, sw = a.shape[:2]
    return a[(np.arange(h) * sh // h)][:, (np.arange(w) * sw // w)]


def paint_mask(rgb, mode):
    """Какие пиксели текстуры кузова перекрашиваются."""
    mx, mn = rgb.max(-1), rgb.min(-1)
    sat = (mx - mn) / np.maximum(mx, 1e-3)
    if mode == "bright":
        return (mx > 0.42) & (sat < 0.16)
    # "dominant": всё, что похоже на самый частый цвет (ливрея R34)
    q = np.clip((rgb * 15).astype(int), 0, 15)
    code = q[..., 0] * 256 + q[..., 1] * 16 + q[..., 2]
    top = np.bincount(code.ravel()).argmax()
    ref = np.array([top // 256, top // 16 % 16, top % 16], np.float32) / 15 + 1 / 30
    return np.linalg.norm(rgb - ref, axis=-1) < 0.17


def build_tiles(cid, slots, parts):
    """Выбрать для каждого слота участок текстуры и переписать uv треугольников."""
    tiles = {"white": dict(w=8, h=8, data=None, normal=None, span=(1, 1))}
    out = []
    for pos, nor, uv, sk, obname in parts:
        s = slots[sk]
        kind, img = s["kind"], s["img"]
        n = len(pos)
        flat = FLAT.get(kind)
        # у стёкол и цветных фонарей без рисунка берём ровный цвет
        use = img is not None and kind not in ("glass",) and min(img.size) >= 16
        tint = KIND[kind if kind != "split" else "tex"][1]
        color = np.tile(np.array([1.0, 1.0, 1.0]), (n, 1))
        if not use:
            c = flat or (s["col"] if img is None else pixels(img)[..., :3].reshape(-1, 3).mean(0))
            if kind == "paint":
                c, tint = (1.0, 1.0, 1.0), BODY
            color[:] = c
            key, uv2 = "white", uv
            ni = s["normal"]
            base = np.floor(uv.min(1, keepdims=True) + 1e-3)
            if ni is not None and kind != "glass" and ((uv - base).max((1, 2)) > 1.02).mean() < 0.03:
                key, uv2 = f"n:{ni.name}", np.clip(uv - base, 0, 1)
                size = max(8, min(ni.size[0], 512))
                tiles.setdefault(key, dict(w=size, h=size, data=None, normal=ni, span=(1, 1)))
            out.append((pos, nor, uv2, key, color, tint, sk, obname))
            continue
        if kind == "paint" and cid not in ("van", "evo5", "hatch", "r34", "rx7", "cobalt"):
            color[:] = 1.0
            out.append((pos, nor, uv, "white", color, BODY, sk, obname))
            continue
        # сдвиг каждого треугольника в основной период
        base = np.floor(uv.min(1, keepdims=True) + 1e-3)
        local = uv - base
        if (local.max((1, 2)) > 1.02).mean() < 0.03:
            off, span, uv2 = (0, 0), (1, 1), np.clip(local, 0, 1)
        else:
            off = np.floor(uv.reshape(-1, 2).min(0) + 1e-3)
            span = np.maximum(np.ceil(uv.reshape(-1, 2).max(0) - off - 1e-3), 1)
            if span.max() > 3:  # слишком частое повторение (протектор, решётка) - средний цвет
                px = pixels(img).reshape(-1, 4)
                solid = px[px[:, 3] > 0.4] if s["cut"] else px
                color[:] = solid[:, :3].mean(0) * (0.7 if s["cut"] else 1.0)
                out.append((pos, nor, uv, "white", color, tint, sk, obname))
                continue
            uv2 = (uv - off) / span
        mode = None
        if kind == "paint":
            mode = "dominant" if cid == "r34" else "bright"
        key = f"{img.name}|{int(off[0])},{int(off[1])},{int(span[0])},{int(span[1])}|{mode}|{s['cut']}|{s['normal'].name if s['normal'] else ''}"
        if key not in tiles:
            big = 1024 if kind == "paint" or cid in ("evo5", "hatch", "van") else 512
            w = min(int(img.size[0] * span[0]), big)
            h = min(int(img.size[1] * span[1]), big)
            tiles[key] = dict(w=max(w, 8), h=max(h, 8), img=img, span=(int(span[0]), int(span[1])), mode=mode, cut=s["cut"], data=True, normal=s["normal"])
        out.append((pos, nor, uv2, key, color, tint, sk, obname))
    return tiles, out


def pack(tiles):
    scale = 1.0
    pad = 4
    while True:
        order = sorted(tiles, key=lambda k: -tiles[k]["h"])
        x = y = row = 0
        rects = {}
        for k in order:
            t = tiles[k]
            f = 1.0 if k == "white" else scale
            w, h = max(8, int(t["w"] * f)), max(8, int(t["h"] * f))
            if x + w + 2 * pad > ATLAS:
                x, y, row = 0, y + row, 0
            rects[k] = (x + pad, y + pad, w, h)
            x += w + 2 * pad
            row = max(row, h + 2 * pad)
        if y + row <= ATLAS:
            return rects
        scale *= 0.85


def bake_normals(tiles, rects, path):
    """Атлас нормалей с той же раскладкой, в половину разрешения."""
    size = ATLAS // 2
    atlas = np.zeros((size, size, 4), np.float32)
    atlas[...] = (0.5, 0.5, 1.0, 1.0)
    for k, (x, y, w, h) in rects.items():
        t = tiles[k]
        if t["normal"] is None:
            continue
        x0, y0, x1, y1 = (x - 4) // 2, (y - 4) // 2, (x + w + 4) // 2, (y + h + 4) // 2
        sx, sy = t["span"]
        one = resize(pixels(t["normal"]), max(1, w // 2 // sx), max(1, h // 2 // sy))
        tile = resize(np.tile(one, (sy, sx, 1)), w // 2, h // 2).copy()
        tile[..., 3] = 1
        left, top = x // 2 - x0, y // 2 - y0
        pad = ((top, y1 - y0 - top - h // 2), (left, x1 - x0 - left - w // 2), (0, 0))
        atlas[y0:y1, x0:x1] = np.pad(tile, pad, mode="edge")
    save_png(atlas, path)


def save_png(atlas, path):
    n = atlas.shape[0]
    img = bpy.data.images.new("atlas", n, n, alpha=True)
    img.alpha_mode = "CHANNEL_PACKED"
    # Blender пишет нижнюю строку последней, а в GL нужна v = 0 в первой строке PNG
    img.pixels.foreach_set(np.ascontiguousarray(atlas[::-1]).ravel())
    img.filepath_raw = path
    img.file_format = "PNG"
    img.save()
    bpy.data.images.remove(img)


def bake_atlas(tiles, rects, path):
    atlas = np.zeros((ATLAS, ATLAS, 4), np.float32)
    atlas[..., 3] = 1
    pad = 4
    for k, (x, y, w, h) in rects.items():
        t = tiles[k]
        if t["data"] is None:
            tile = np.ones((h, w, 4), np.float32)
        else:
            sx, sy = t["span"]
            one = resize(pixels(t["img"]), max(1, w // sx), max(1, h // sy))
            tile = resize(np.tile(one, (sy, sx, 1)), w, h).copy()
            a = np.where(tile[..., 3] < 0.4, 0.0, 1.0) if t["cut"] else np.ones(tile.shape[:2])
            if t["mode"]:
                a = np.where(paint_mask(tile[..., :3], t["mode"]) & (a > 0), 128 / 255, a)
            tile[..., 3] = a
        atlas[y - pad : y + h + pad, x - pad : x + w + pad] = np.pad(tile, ((pad, pad), (pad, pad), (0, 0)), mode="edge")
    save_png(atlas, path)


# -------------------------------- геометрия ---------------------------------


def make_verts(pos, nor, uv, color, mat, tint):
    """pos/nor уже в координатах игры, uv - в атласе 0..1."""
    n = len(pos)
    v = np.zeros(n * 3, VTX)
    v["p"] = pos.reshape(-1, 3)
    nn = nor.reshape(-1, 3)
    nn = nn / np.maximum(np.linalg.norm(nn, axis=1, keepdims=True), 1e-9)
    v["n"] = np.round(nn * 127)
    v["m"] = mat
    v["t"] = tint
    v["c"] = np.repeat(np.clip(np.round(color * 127.5), 0, 255), 3, axis=0)
    v["uv"] = np.round(np.clip(uv.reshape(-1, 2), 0, 1) * 65535)
    return v


def index(soup):
    if not len(soup):
        return soup, np.zeros(0, np.uint32)
    verts, idx = np.unique(soup.view(f"V{soup.dtype.itemsize}"), return_inverse=True)
    return verts.view(soup.dtype), idx.astype("<u4").ravel()


def decimate(soup, target):
    """Упростить суп треугольников модификатором Blender (с сохранением UV и материалов)."""
    n = len(soup) // 3
    if n <= target:
        return soup
    keys = np.zeros(n * 3, [("m", "u1"), ("c", "u1", 3), ("t", "u1")])
    for f in ("m", "c", "t"):
        keys[f] = soup[f]
    uniq, inv = np.unique(keys.view("V5"), return_inverse=True)
    face_mat = inv.ravel()[::3]
    pts, vi = np.unique(np.round(soup["p"], 4), axis=0, return_inverse=True)
    vi = vi.ravel().reshape(n, 3)
    good = (vi[:, 0] != vi[:, 1]) & (vi[:, 1] != vi[:, 2]) & (vi[:, 0] != vi[:, 2])
    me = bpy.data.meshes.new("d")
    me.from_pydata(pts.tolist(), [], vi[good].tolist())
    # from_pydata сохраняет порядок граней и их углов
    me.uv_layers.new()
    me.uv_layers[0].data.foreach_set("uv", (soup["uv"].reshape(n, 3, 2)[good] / 65535.0).astype(np.float32).ravel())
    for i in range(len(uniq)):
        me.materials.append(bpy.data.materials.new(f"d{i}"))
    me.polygons.foreach_set("material_index", face_mat[good].astype(np.int32))
    for p in me.polygons:
        p.use_smooth = True
    me.set_sharp_from_angle(angle=math.radians(40))
    ob = bpy.data.objects.new("d", me)
    bpy.context.scene.collection.objects.link(ob)
    mod = ob.modifiers.new("d", "DECIMATE")
    mod.ratio = target / n
    mod.use_collapse_triangulate = True
    ev = ob.evaluated_get(bpy.context.evaluated_depsgraph_get())
    m2 = ev.to_mesh()
    m2.calc_loop_triangles()
    k = len(m2.loop_triangles)
    a = np.empty(k * 3, np.int32)
    l = np.empty(k * 3, np.int32)
    mi = np.empty(k, np.int32)
    m2.loop_triangles.foreach_get("vertices", a)
    m2.loop_triangles.foreach_get("loops", l)
    m2.loop_triangles.foreach_get("material_index", mi)
    co = np.empty(len(m2.vertices) * 3, np.float32)
    m2.vertices.foreach_get("co", co)
    cn = np.empty(len(m2.loops) * 3, np.float32)
    m2.corner_normals.foreach_get("vector", cn)
    uv = np.empty(len(m2.loops) * 2, np.float32)
    m2.uv_layers[0].data.foreach_get("uv", uv)
    v = np.zeros(k * 3, VTX)
    v["p"] = co.reshape(-1, 3)[a]
    v["n"] = np.round(cn.reshape(-1, 3)[l] * 127)
    v["uv"] = np.round(np.clip(uv.reshape(-1, 2)[l], 0, 1) * 65535)
    info = uniq.view(keys.dtype)[np.repeat(mi, 3)]
    for f in ("m", "c", "t"):
        v[f] = info[f]
    ev.to_mesh_clear()
    bpy.data.objects.remove(ob)
    return v


def slim(body, target):
    """Упрощать всё, кроме краски: после decimate на лаке идут разводы в отражениях."""
    if len(body) // 3 <= target:
        return body
    paint = body["m"].reshape(-1, 3)[:, 0] == PAINT
    paint = np.repeat(paint, 3)
    rest = body[~paint]
    return np.concatenate([body[paint], decimate(rest, max(target - paint.sum() // 3, 20000))])


def islands(pos):
    """Номер связной части для каждого треугольника (связь по общим точкам)."""
    _, vi = np.unique(np.round(pos.reshape(-1, 3), 4), axis=0, return_inverse=True)
    vi = vi.ravel().reshape(-1, 3)
    parent = np.arange(vi.max() + 1)

    def find(a):
        while parent[a] != a:
            parent[a] = parent[parent[a]]
            a = parent[a]
        return a

    for a, b, c in vi:
        ra = find(a)
        for o in (b, c):
            ro = find(o)
            if ro != ra:
                parent[ro] = ra
    return np.array([find(a) for a in vi[:, 0]])


def split_wheels(pos, is_wheel, half_w):
    """Разложить колёсные треугольники по колёсам. Вернуть [(центр, радиус, маска)]."""
    cent = pos.mean(1)
    res = []
    for side in (-1, 1):
        sel = is_wheel & (cent[:, 0] * side > 0)
        ys = np.sort(cent[sel, 1])
        cuts = [(ys[i] + ys[i + 1]) / 2 for i in np.nonzero(np.diff(ys) > 0.35)[0]]
        lo = -1e9
        for hi in cuts + [1e9]:
            m = sel & (cent[:, 1] > lo) & (cent[:, 1] <= hi)
            lo = hi
            if m.sum() < 20:
                continue
            p = pos[m].reshape(-1, 3)
            a, b = p.min(0), p.max(0)
            res.append(((a + b) / 2, (b[2] - a[2]) / 2, m))
    return res


def van_wheel_mask(pos, half_w):
    """У фургона один материал: колёса ищем геометрически."""
    p = pos.reshape(-1, 3)
    low = p[(p[:, 2] < 0.03)]
    mask = np.zeros(len(pos), bool)
    isl = islands(pos)
    for front in (1, -1):
        y = low[low[:, 1] * front > 0][:, 1]
        yc = (y.min() + y.max()) / 2
        # радиус: половина длины островка, касающегося земли
        ground = np.unique(isl[(pos[:, :, 2].min(1) < 0.03) & (pos[:, :, 1].mean(1) * front > 0)])
        r = max(np.ptp(pos[isl == g][:, :, 2]) for g in ground) / 2
        for g in np.unique(isl):
            q = pos[isl == g].reshape(-1, 3)
            inside = np.hypot(q[:, 1] - yc, q[:, 2] - r).max() < r * 1.08
            one_side = q[:, 0].min() * q[:, 0].max() > 0
            if inside and one_side and np.abs(q[:, 0]).min() > half_w * 0.4:
                mask |= isl == g
    return mask


# ----------------------------- спойлеры и неон ------------------------------


def box_soup(x0, x1, y0, y1, z0, z1, color, mat, tint, white):
    """Коробка в координатах Blender -> вершины в координатах игры."""
    c = np.array([[x, y, z] for x in (x0, x1) for y in (y0, y1) for z in (z0, z1)])
    faces = [((0, 1, 3, 2), (-1, 0, 0)), ((4, 6, 7, 5), (1, 0, 0)), ((0, 4, 5, 1), (0, -1, 0)),
             ((2, 3, 7, 6), (0, 1, 0)), ((0, 2, 6, 4), (0, 0, -1)), ((1, 5, 7, 3), (0, 0, 1))]
    pos, nor = [], []
    for q, n in faces:
        for tri in ((0, 1, 2), (0, 2, 3)):
            pos.append([c[q[i]] for i in tri])
            nor.append([n] * 3)
    pos, nor = np.array(pos), np.array(nor, float)
    uv = np.tile(np.array(white), (len(pos), 3, 1))
    col = np.tile(np.array(color, float), (len(pos), 1))
    return make_verts(pos[..., [0, 2, 1]], nor[..., [0, 2, 1]], uv, col, mat, tint)


def extras(pos, L, half_w, white):
    """Спойлеры по высоте кормы модели и неоновые полосы под порогами."""
    p = pos.reshape(-1, 3)
    tail = p[(p[:, 1] < -L / 2 + 0.45) & (np.abs(p[:, 0]) < 0.35)]
    deck = float(tail[:, 2].max())
    ymin = float(tail[tail[:, 2] > deck - 0.05][:, 1].min())
    w = half_w * 0.78
    black = (0.07, 0.07, 0.08)
    lip = box_soup(-w, w, ymin - 0.02, ymin + 0.14, deck - 0.01, deck + 0.05, (1, 1, 1), PAINT, BODY, white)
    wing = [box_soup(-w - 0.02, w + 0.02, ymin - 0.04, ymin + 0.24, deck + 0.22, deck + 0.26, (1, 1, 1), PAINT, BODY, white)]
    for s in (-1, 1):
        wing.append(box_soup(s * w * 0.62 - 0.02, s * w * 0.62 + 0.02, ymin + 0.06, ymin + 0.16, deck - 0.08, deck + 0.22, black, PLASTIC, FIXED, white))
        wing.append(box_soup(s * (w + 0.02) - 0.012, s * (w + 0.02) + 0.012, ymin - 0.06, ymin + 0.26, deck + 0.17, deck + 0.32, black, PLASTIC, FIXED, white))
    glow = []
    for s in (-1, 1):
        x = s * (half_w - 0.14)
        glow.append(box_soup(x - 0.03, x + 0.03, -L * 0.24, L * 0.24, 0.14, 0.17, (1, 1, 1), EMIT, GLOW, white))
    return lip, np.concatenate(wing), np.concatenate(glow)


# ---------------------------------- сборка ----------------------------------


def tangents(v):
    """Касательные для карт нормалей: (N, 4) u8 - направление роста u и знак бинормали."""
    n = len(v) // 3
    p = v["p"].reshape(n, 3, 3).astype(np.float64)
    uv = v["uv"].reshape(n, 3, 2) / 65535.0
    e1, e2 = p[:, 1] - p[:, 0], p[:, 2] - p[:, 0]
    d1, d2 = uv[:, 1] - uv[:, 0], uv[:, 2] - uv[:, 0]
    det = d1[:, 0] * d2[:, 1] - d2[:, 0] * d1[:, 1]
    ok = np.abs(det) > 1e-12
    r = np.where(ok, 1.0 / np.where(ok, det, 1.0), 0.0)[:, None]
    t = (e1 * d2[:, 1:] - e2 * d1[:, 1:]) * r
    b = (e2 * d1[:, :1] - e1 * d2[:, :1]) * r
    t /= np.maximum(np.linalg.norm(t, axis=1, keepdims=True), 1e-12)
    b /= np.maximum(np.linalg.norm(b, axis=1, keepdims=True), 1e-12)
    # усредняем по общим вершинам с одинаковой стороной развёртки
    sign = np.where(det < 0, -1.0, 1.0)
    key = np.zeros(n * 3, [("p", "<f4", 3), ("n", "i1", 3), ("uv", "<u2", 2), ("s", "i1")])
    key["p"], key["n"], key["uv"] = v["p"], v["n"], v["uv"]
    nor = v["n"] / 127.0
    face_t, face_b = np.repeat(t, 3, axis=0), np.repeat(b, 3, axis=0)
    hand = np.where((np.cross(nor, face_t) * face_b).sum(1) < 0, -1, 1)
    key["s"] = hand
    _, inv = np.unique(key.view(f"V{key.dtype.itemsize}"), return_inverse=True)
    inv = inv.ravel()
    acc = np.zeros((inv.max() + 1, 3))
    np.add.at(acc, inv, face_t)
    tv = acc[inv]
    tv -= nor * (tv * nor).sum(1, keepdims=True)
    length = np.linalg.norm(tv, axis=1, keepdims=True)
    good = (length[:, 0] > 1e-6) & np.repeat(ok, 3)
    tv /= np.maximum(length, 1e-12)
    out = np.full((n * 3, 4), 128, np.uint8)
    out[good, :3] = np.clip(np.round(tv[good] * 127 + 128), 0, 255)
    out[good, 3] = np.where(hand[good] > 0, 255, 0)
    return out


def write_nsm(path, groups):
    out = [struct.pack("<I", len(groups))]
    for name, soup in groups.items():
        full = np.zeros(len(soup), VTXT)
        for field in VTX.names:
            full[field] = soup[field]
        full["tg"] = tangents(soup)
        v, i = index(full)
        b = ("t:" + name).encode()
        out += [struct.pack("<I", len(b)), b, struct.pack("<II", len(v), len(i)), v.tobytes(), i.tobytes()]
    with open(path, "wb") as f:
        f.write(zlib.compress(b"".join(out), 9))


def convert(cid, src):
    fname, length, front_plus = CARS[cid]
    bpy.ops.wm.read_factory_settings(use_empty=True)
    _pixels.clear()
    bpy.ops.import_scene.gltf(filepath=glob.glob(os.path.join(src, "**", fname + ".glb"), recursive=True)[0])
    bpy.context.view_layer.update()
    slots, parts = read_scene(cid)

    allp = np.concatenate([p[0].reshape(-1, 3) for p in parts])
    lo, hi = allp.min(0), allp.max(0)
    k = length / (hi[1] - lo[1])
    origin = np.array([(lo[0] + hi[0]) / 2, (lo[1] + hi[1]) / 2, lo[2]])
    turn = np.array([1, 1, 1]) if front_plus else np.array([-1, -1, 1])
    parts = [((p - origin) * k * turn, n * turn, u, sk, o) for p, n, u, sk, o in parts]

    tiles, parts = build_tiles(cid, slots, parts)
    rects = pack(tiles)
    bake_atlas(tiles, rects, os.path.join(ROOT, "assets", cid + ".png"))
    bake_normals(tiles, rects, os.path.join(ROOT, "assets", cid + "_n.png"))
    white = ((rects["white"][0] + 4) / ATLAS, (rects["white"][1] + 4) / ATLAS)

    pos = np.concatenate([p[0] for p in parts])
    nor = np.concatenate([p[1] for p in parts])
    uvs, cols, mats, tints, wheel, kinds = [], [], [], [], [], []
    for p, _, uv, key, color, tint, sk, _ in parts:
        x, y, w, h = rects[key]
        n = len(p)
        if key == "white":
            uv2 = np.tile(np.array(white), (n, 3, 1))
        else:
            # полтекселя внутрь, чтобы не цеплять соседей
            uv2 = (np.array([x + 0.5, y + 0.5]) + uv * np.array([w - 1, h - 1])) / ATLAS
        kind = slots[sk]["kind"]
        kk = np.full(n, kind, dtype=object)
        if kind == "split":  # общий материал стёкол: верх - окна, низ и края - колпаки фар
            c = p.mean(1)
            lamp = (c[:, 2] < 0.9) | (np.abs(c[:, 1]) > length / 2 - 0.3)
            kk[:] = np.where(lamp, "drop", "glass")
            color = color.copy()
            color[:] = FLAT["glass"]
        uvs.append(uv2)
        cols.append(color)
        kinds.append(kk)
        mats.append(np.array([KIND.get(q, (GLASS, 0))[0] for q in kk]))
        tints.append(np.full(n, tint))
        wheel.append(np.full(n, kind in WHEEL_KINDS))
    uvs, cols, kinds = np.concatenate(uvs), np.concatenate(cols), np.concatenate(kinds)
    mats, tints, wheel = np.concatenate(mats), np.concatenate(tints), np.concatenate(wheel)
    keep = kinds != "drop"
    pos, nor, uvs, cols, kinds, mats, tints, wheel = (a[keep] for a in (pos, nor, uvs, cols, kinds, mats, tints, wheel))

    half_w = float(np.percentile(np.abs(pos[:, :, 0]), 99.5))
    if cid == "van":
        wheel = van_wheel_mask(pos, half_w)
        mats = np.where(wheel, TIRE, mats)
    wheels = split_wheels(pos, wheel, half_w)
    in_wheel = np.zeros(len(pos), bool)
    for _, _, m in wheels:
        in_wheel |= m

    def soup(mask, shift=None):
        p = pos[mask] - (0 if shift is None else shift)
        v = make_verts(p[..., [0, 2, 1]], nor[mask][..., [0, 2, 1]], uvs[mask], cols[mask], 0, 0)
        v["m"] = np.repeat(mats[mask], 3)
        v["t"] = np.repeat(tints[mask], 3)
        return v

    body = soup(~in_wheel)
    traffic = cid in ("sedan", "hatch", "van", "truck")
    lip, wing, glow = extras(pos[~in_wheel], length, half_w, white)
    groups = {"body": slim(body, 45000 if traffic else 80000), "lod": decimate(body, 5000), "glow": glow}
    if not traffic:
        groups["sp1"], groups["sp2"] = lip, wing
    meta_wheels = []
    for i, (c, r, m) in enumerate(wheels):
        groups[f"wheel{i}"] = decimate(soup(m, c), 9000)
        meta_wheels.append([float(c[0]), float(c[2]), float(c[1]), float(r)])

    # центры фар и стопов для ореолов
    cent = pos.mean(1)

    def lamp(front, default):
        m = (cent[:, 1] * front > length / 2 - 0.55) & (kinds == ("head" if front > 0 else "tail"))
        if m.sum() < 4:
            return default
        return [float(np.abs(cent[m, 0]).mean()), float(cent[m, 2].mean())]

    write_nsm(os.path.join(ROOT, "assets", cid + ".nsm"), groups)
    body_top = float(pos[:, :, 2].max())
    info = dict(
        l=length, w=2 * half_w, h=body_top, wheels=meta_wheels,
        head=lamp(1, [half_w * 0.66, 0.66 if body_top < 1.8 else 0.8]),
        tail=lamp(-1, [half_w * 0.68, 0.82 if body_top < 1.8 else 0.9]),
    )
    print(f"{cid}: кузов {len(groups['body']) // 3} тр., lod {len(groups['lod']) // 3}, колёс {len(meta_wheels)}", info, flush=True)
    return info


def write_rust(data):
    def f(x):
        return f"{x:.3f}"

    out = ["// Сгенерировано tools/blender/import_models.py - не редактировать вручную.", "",
           "pub struct CarData {", "    pub id: &'static str,", "    pub l: f32,", "    pub w: f32,",
           "    /// [x, y] фары и стоп-сигнала", "    pub head: [f32; 2],", "    pub tail: [f32; 2],",
           "    /// колёса: [x, y, z, радиус]", "    pub wheels: &'static [[f32; 4]],", "}", "",
           "pub const CARS: &[CarData] = &["]
    for cid in CARS:
        if cid not in data:
            continue
        d = data[cid]
        wh = ", ".join("[" + ", ".join(map(f, w)) + "]" for w in d["wheels"])
        out.append(f"    CarData {{ id: \"{cid}\", l: {f(d['l'])}, w: {f(d['w'])}, head: [{', '.join(map(f, d['head']))}], "
                   f"tail: [{', '.join(map(f, d['tail']))}], wheels: &[{wh}] }},")
    out += ["];", "", "pub fn get(id: &str) -> &'static CarData {", "    CARS.iter().find(|c| c.id == id).expect(\"нет данных о машине\")", "}"]
    with open(os.path.join(ROOT, "src", "cardata.rs"), "w") as fh:
        fh.write("\n".join(out) + "\n")


if __name__ == "__main__":
    args = sys.argv[sys.argv.index("--") + 1 :] if "--" in sys.argv else sys.argv[1:]
    src, ids = args[0], args[1:] or list(CARS)
    cache = os.path.join(ROOT, "target", "cardata.json")
    data = json.load(open(cache)) if os.path.exists(cache) else {}
    for cid in ids:
        data[cid] = convert(cid, src)
        os.makedirs(os.path.dirname(cache), exist_ok=True)
        json.dump(data, open(cache, "w"))
    write_rust(data)
