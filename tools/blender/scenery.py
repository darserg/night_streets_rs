"""High-poly окружение: башни, фонарь, отбойник, деревья, арка, столб срезки.

    python tools/blender/scenery.py [--preview выход.png]
"""
import math
import os
import random
import sys

sys.path.insert(0, os.path.dirname(os.path.abspath(__file__)))
from common import *  # noqa: E402,F403

ROOT = os.path.abspath(os.path.join(os.path.dirname(__file__), "..", ".."))


def rgb(r, g, b):
    return (r / 255, g / 255, b / 255)


def mats():
    return {
        "wall": material(CONCRETE, rgb(92, 94, 112), WINDOW),
        "trim": material(CONCRETE, rgb(140, 142, 158), WINDOW),
        "dark": material(PLASTIC, rgb(22, 24, 34)),
        "glass": material(GLASS, rgb(30, 42, 74)),
        "warm": material(EMIT, rgb(255, 214, 135), WINDOW),
        "cool": material(EMIT, rgb(145, 200, 255), WINDOW),
        "soft": material(EMIT, rgb(215, 190, 150), WINDOW),
        "metal": material(METAL, rgb(105, 110, 125)),
        "pole": material(METAL, rgb(70, 72, 88)),
        "lamp": material(EMIT, rgb(255, 222, 160)),
        "concrete": material(CONCRETE, rgb(125, 124, 132)),
        "stripe": material(PLASTIC, (1, 1, 1), WINDOW),
        "reflector": material(EMIT, rgb(255, 150, 40)),
        "bark": material(CONCRETE, rgb(84, 62, 48)),
        "leaf": material(FOLIAGE, rgb(52, 104, 62)),
        "leaf2": material(FOLIAGE, rgb(70, 118, 54)),
        "yellow": material(PLASTIC, rgb(250, 200, 30)),
        "black": material(PLASTIC, rgb(25, 25, 25)),
        "white": material(PLASTIC, rgb(230, 230, 232)),
        "neon": material(EMIT, rgb(255, 50, 165)),
        "cyan": material(EMIT, rgb(40, 215, 255)),
    }


class Batch:
    """Много коробок в одном меше (быстро и без объектов на каждую)."""

    def __init__(self, name):
        self.name, self.bm, self.mats = name, bmesh.new(), []

    def slot(self, mat):
        if mat not in self.mats:
            self.mats.append(mat)
        return self.mats.index(mat)

    def quad(self, pts, mat):
        f = self.bm.faces.new([self.bm.verts.new(p) for p in pts])
        f.material_index = self.slot(mat)

    def box(self, c, s, mat):
        x, y, z = (v / 2 for v in s)
        k = [Vector((c[0] + i * x, c[1] + j * y, c[2] + m * z)) for i in (-1, 1) for j in (-1, 1) for m in (-1, 1)]
        for a, b, cc, d in ((0, 1, 3, 2), (4, 6, 7, 5), (0, 4, 5, 1), (2, 3, 7, 6), (0, 2, 6, 4), (1, 5, 7, 3)):
            self.quad((k[a], k[b], k[cc], k[d]), mat)

    def done(self):
        return obj_from_bm(self.name, self.bm, self.mats)


def tower(idx, height, m, detail=True):
    """Башня 20x20 м: пилястры, карнизы, окна в нишах с переплётами, крыша с техникой."""
    rng = random.Random(100 + idx)
    b = Batch(f"tower{idx}{'' if detail else '_lo'}")
    floor, bays, half = 3.4, 6, 10.0
    floors = int((height - 6.0) // floor)
    base_h = height - floors * floor
    bay = (2 * half - 1.2) / bays
    ribbon = idx % 3 == 1
    lit_share = rng.uniform(0.25, 0.5)
    for side in range(4):
        rot = Matrix.Rotation(side * math.pi / 2, 4, "Z")

        def at(u, z, depth=0.0):
            return rot @ Vector((u, half - depth, z))

        def quad(u0, u1, z0, z1, mat, depth=0.0):
            b.quad((at(u0, z0, depth), at(u1, z0, depth), at(u1, z1, depth), at(u0, z1, depth)), mat)

        def block(u, z, w, h, d, mat, out=0.0):
            pts = [at(u + i * w / 2, z + k * h / 2, -out + (d if j else 0)) for i in (-1, 1) for j in (0, 1) for k in (-1, 1)]
            for a, c, e, f in ((0, 1, 3, 2), (4, 6, 7, 5), (0, 4, 5, 1), (2, 3, 7, 6), (0, 2, 6, 4), (1, 5, 7, 3)):
                b.quad((pts[a], pts[c], pts[e], pts[f]), mat)

        # цоколь с витринами и козырьком
        quad(-half, half, 0, base_h, m["dark"])
        for k in range(bays):
            u = -half + 0.6 + bay * (k + 0.5)
            block(u, base_h * 0.38, bay * 0.82, base_h * 0.62, 0.05, m["warm"] if rng.random() < 0.3 else m["glass"], 0.04)
            block(u, base_h * 0.38, 0.07, base_h * 0.62, 0.05, m["metal"], 0.08)
        block(0, base_h * 0.80, 2 * half + 0.6, 0.25, 0.9, m["trim"], 0.55)
        # этажи
        for fl in range(floors):
            z0 = base_h + fl * floor
            z1 = z0 + floor
            sill, head = z0 + 0.95, z1 - 0.45
            quad(-half, half, z0, sill, m["wall"])
            quad(-half, half, head, z1, m["wall"])
            quad(-half, -half + 0.6, sill, head, m["wall"])
            quad(half - 0.6, half, sill, head, m["wall"])
            whole = rng.random() < 0.08
            for k in range(bays):
                u0 = -half + 0.6 + bay * k
                gap = 0.08 if ribbon else 0.42
                a, c = u0 + gap, u0 + bay - gap
                quad(u0, a, sill, head, m["wall"])
                quad(c, u0 + bay, sill, head, m["wall"])
                lit = whole or rng.random() < lit_share
                mat = m[rng.choice(("warm", "warm", "cool", "soft"))] if lit else m["glass"]
                if not detail:  # издалека: плоское окно без откосов и переплётов
                    quad(a, c, sill, head, mat)
                    rng.random()
                    continue
                d = 0.32
                quad(a, c, sill, head, mat, d)
                # откосы ниши, переплёт, подоконник
                b.quad((at(a, sill), at(c, sill), at(c, sill, d), at(a, sill, d)), m["trim"])
                b.quad((at(a, head, d), at(c, head, d), at(c, head), at(a, head)), m["wall"])
                b.quad((at(a, sill), at(a, sill, d), at(a, head, d), at(a, head)), m["wall"])
                b.quad((at(c, sill, d), at(c, sill), at(c, head), at(c, head, d)), m["wall"])
                quad((a + c) / 2 - 0.035, (a + c) / 2 + 0.035, sill, head, m["dark"], d - 0.03)
                quad(a, c, head - 0.55, head - 0.49, m["dark"], d - 0.04)
                block((a + c) / 2, sill - 0.05, c - a + 0.14, 0.1, 0.22, m["trim"], 0.1)
                if rng.random() < 0.05 and not ribbon:
                    block((a + c) / 2 + 0.3, sill - 0.42, 0.8, 0.5, 0.35, m["metal"], 0.34)
            if fl % 4 == 3:
                block(0, z1, 2 * half + 0.35, 0.22, 0.4, m["trim"], 0.18)
        # пилястры и парапет
        for k in range(bays + 1):
            if k % (2 if idx % 2 else 3) == 0:
                block(-half + 0.6 + bay * k, (base_h + height) / 2, 0.36, height - base_h, 0.2, m["trim"], 0.16)
        block(0, height + 0.5, 2 * half + 0.3, 1.0, 0.35, m["trim"], 0.12)
    # крыша и надстройки
    b.quad([(x, y, height) for x, y in ((-half, -half), (half, -half), (half, half), (-half, half))], m["dark"])
    for _ in range(7 if detail else 3):
        w, d, h = rng.uniform(1.5, 4), rng.uniform(1.5, 4), rng.uniform(0.8, 2.6)
        x, y = rng.uniform(-6.5, 6.5), rng.uniform(-6.5, 6.5)
        b.box((x, y, height + h / 2), (w, d, h), m["metal"])
        for k in range(5 if detail else 0):
            b.box((x, y - d / 2 - 0.03, height + h * (0.2 + 0.14 * k)), (w * 0.8, 0.06, h * 0.06), m["dark"])
    obs = [b.done()]
    if not detail:
        return obs
    obs.append(cylinder("tank", (4.5, -4.5, height + 1.6), (4.5, -4.5, height + 4.4), 1.7, m["metal"], seg=32, bevel=0.08))
    obs.append(cylinder("tankcap", (4.5, -4.5, height + 4.4), (4.5, -4.5, height + 5.3), 1.8, m["dark"], r1=0.1, seg=32))
    for dx in (-1.1, 1.1):
        for dy in (-1.1, 1.1):
            obs.append(cylinder("leg", (4.5 + dx, -4.5 + dy, height), (4.5 + dx, -4.5 + dy, height + 1.7), 0.1, m["pole"], seg=8))
    top = height + (14 if idx >= 4 else 6)
    obs.append(cylinder("mast", (-5, 5, height), (-5, 5, top), 0.14, m["pole"], r1=0.05, seg=10))
    obs.append(box("beacon", (-5, 5, top), (0.35, 0.35, 0.35), m["neon"]))
    if idx % 2 == 0:  # неоновая кромка
        neon = m["cyan" if idx % 4 == 0 else "neon"]
        for a, c in (((0, half + 0.2), (2 * half, 0.1)), ((0, -half - 0.2), (2 * half, 0.1)), ((half + 0.2, 0), (0.1, 2 * half)), ((-half - 0.2, 0), (0.1, 2 * half))):
            obs.append(box("neon", (a[0], a[1], height + 0.1), (c[0], c[1], 0.14), neon))
    return obs


def tube(name, pts, radii, mat, seg=20):
    """Труба переменного радиуса вдоль ломаной."""
    bm = bmesh.new()
    rings = []
    for i, p in enumerate(pts):
        d = (Vector(pts[min(i + 1, len(pts) - 1)]) - Vector(pts[max(i - 1, 0)])).normalized()
        q = Vector((0, 0, 1)).rotation_difference(d)
        rings.append([bm.verts.new(Vector(p) + q @ Vector((math.cos(2 * math.pi * k / seg) * radii[i], math.sin(2 * math.pi * k / seg) * radii[i], 0))) for k in range(seg)])
    for a, c in zip(rings, rings[1:]):
        for k in range(seg):
            j = (k + 1) % seg
            bm.faces.new((a[k], a[j], c[j], c[k]))
    bm.faces.new(rings[0])
    bm.faces.new(rings[-1])
    bmesh.ops.recalc_face_normals(bm, faces=bm.faces)
    ob = obj_from_bm(name, bm, [mat])
    shade(ob, 50)
    return ob


def lamp(m):
    """Столб с изогнутым кронштейном; светильник на 1 м в сторону +y (дороги), высота 7 м."""
    pts = [(0, 0, 0), (0, 0, 2.0), (0, 0, 4.0), (0, 0, 5.8)]
    rad = [0.13, 0.11, 0.095, 0.08]
    for k in range(1, 13):
        a = k / 12 * math.pi / 2
        pts.append((0, (1 - math.cos(a)) * 0.85, 5.8 + math.sin(a) * 1.3))
        rad.append(0.075 - 0.02 * k / 12)
    obs = [tube("pole", pts, rad, m["pole"])]
    obs.append(cylinder("base", (0, 0, 0), (0, 0, 0.55), 0.24, m["concrete"], r1=0.19, bevel=0.03))
    obs.append(cylinder("collar", (0, 0, 0.55), (0, 0, 0.72), 0.17, m["metal"], bevel=0.02))
    obs.append(box("door", (0, -0.12, 1.05), (0.10, 0.03, 0.45), m["metal"], 0.02))
    obs.append(box("head", (0, 1.05, 7.10), (0.46, 0.72, 0.18), m["pole"], 0.08, 4))
    obs.append(box("lens", (0, 1.08, 6.99), (0.34, 0.52, 0.06), m["lamp"], 0.03))
    for k in range(5):
        obs.append(box("fin", (0, 0.84 + 0.11 * k, 7.21), (0.34, 0.03, 0.05), m["metal"], 0.01))
    return obs


def barrier(m):
    """Бетонный отбойник длиной 2 м вдоль y, высота 1 м."""
    prof = [(-0.30, 0.0), (-0.30, 0.09), (-0.22, 0.16), (-0.12, 0.34), (-0.095, 0.78), (-0.075, 0.82), (0.075, 0.82), (0.095, 0.78), (0.12, 0.34), (0.22, 0.16), (0.30, 0.09), (0.30, 0.0)]
    bm = bmesh.new()
    a = [bm.verts.new((x, -0.985, z)) for x, z in prof]
    b = [bm.verts.new((x, 0.985, z)) for x, z in prof]
    bm.faces.new(a)
    bm.faces.new(b)
    for k in range(len(prof)):
        j = (k + 1) % len(prof)
        bm.faces.new((a[k], a[j], b[j], b[k]))
    bmesh.ops.recalc_face_normals(bm, faces=bm.faces)
    body = obj_from_bm("jersey", bm, [m["concrete"]])
    modifier(body, "BEVEL", width=0.015, segments=2, limit_method="ANGLE")
    shade(body, 45)
    obs = [body]
    obs.append(box("cap", (0, 0, 0.91), (0.13, 1.94, 0.17), m["stripe"], 0.025, 2))
    for y in (-0.5, 0.5):
        for x in (-0.108, 0.108):
            obs.append(box("refl", (x, y, 0.60), (0.02, 0.16, 0.07), m["reflector"]))
    for x in (-0.27, 0.27):
        obs.append(box("drain", (x, 0, 0.05), (0.07, 0.34, 0.07), m["dark"]))
    return obs


def tree(idx, m):
    rng = random.Random(500 + idx)
    top = Vector((0, 0, 3.0))
    obs = [tube("trunk", [(0, 0, 0), (0.05, 0, 1.0), (0, 0.04, 2.0), tuple(top)], [0.22, 0.17, 0.13, 0.08], m["bark"], 10)]
    centers = []
    for k in range(5):
        a = 2 * math.pi * k / 5 + rng.uniform(-0.3, 0.3)
        end = Vector((math.cos(a) * rng.uniform(0.7, 1.3), math.sin(a) * rng.uniform(0.7, 1.3), rng.uniform(2.9, 4.0)))
        obs.append(tube("branch", [(0, 0, 1.8 + 0.2 * k), tuple(end * 0.6 + Vector((0, 0, 0.8))), tuple(end)], [0.08, 0.05, 0.02], m["bark"], 6))
        centers.append(end)
    centers.append(Vector((0, 0, 4.4)))
    bm = bmesh.new()
    for c in centers:
        rad = rng.uniform(0.75, 1.15)
        for _ in range(190):  # отдельные листья по поверхности кроны
            d = Vector((rng.gauss(0, 1), rng.gauss(0, 1), rng.gauss(0, 1))).normalized()
            p = c + d * rad * rng.uniform(0.6, 1.0)
            u = d.orthogonal().normalized() * rng.uniform(0.12, 0.22)
            v = d.cross(u).normalized() * u.length * 0.55
            tilt = d * rng.uniform(-0.08, 0.08)
            f = bm.faces.new([bm.verts.new(q) for q in (p + u, p + v + tilt, p - u, p - v + tilt)])
            f.material_index = rng.randrange(2)
    obs.append(obj_from_bm("crown", bm, [m["leaf"], m["leaf2"]]))
    return obs


def arch(m):
    """Стартовый портал: внутренний пролёт 28 м, ферма из труб и клетчатый баннер."""
    obs = []
    half = 14.0
    for sx in (-1, 1):
        for dx in (-0.4, 0.4):
            for dy in (-0.4, 0.4):
                obs.append(cylinder("post", (sx * half + dx, dy, 0), (sx * half + dx, dy, 9.2), 0.11, m["metal"], seg=16))
        for k in range(8):
            z0, z1 = k * 1.15, (k + 1) * 1.15
            s = 1 if k % 2 else -1
            for dy in (-0.4, 0.4):
                obs.append(cylinder("brace", (sx * half - 0.4 * s, dy, z0), (sx * half + 0.4 * s, dy, z1), 0.05, m["metal"], seg=8))
        obs.append(box("foot", (sx * half, 0, 0.2), (1.5, 1.5, 0.4), m["concrete"], 0.08))
    for dy in (-0.4, 0.4):
        for z in (7.0, 9.2):
            obs.append(cylinder("chord", (-half, dy, z), (half, dy, z), 0.11, m["metal"], seg=16))
        for k in range(28):
            x0 = -half + k
            obs.append(cylinder("web", (x0, dy, 7.0 if k % 2 else 9.2), (x0 + 1, dy, 9.2 if k % 2 else 7.0), 0.05, m["metal"], seg=8))
    b = Batch("banner")
    for k in range(36):
        for j in range(3):
            x = -half + 0.5 + (k + 0.5) * 27.0 / 36
            for dy in (-0.53, 0.53):
                b.box((x, dy, 7.5 + j * 0.6), (0.75, 0.04, 0.6), m["white" if (k + j) % 2 else "black"])
    obs.append(b.done())
    for k in range(15):
        x = -12.6 + 1.8 * k
        obs.append(box("spot", (x, 0, 6.82), (0.5, 0.35, 0.2), m["pole"], 0.05))
        obs.append(box("spotlens", (x, 0, 6.70), (0.34, 0.24, 0.04), m["lamp"]))
    obs.append(box("edge", (0, 0, 9.42), (28.6, 0.12, 0.12), m["cyan"]))
    return obs


def pillar(m):
    """Жёлто-чёрный столб у въезда в срезку."""
    obs = [cylinder("foot", (0, 0, 0), (0, 0, 0.3), 1.0, m["concrete"], bevel=0.06, seg=40)]
    for k in range(8):
        obs.append(cylinder("band", (0, 0, 0.3 + k * 0.45), (0, 0, 0.75 + k * 0.45), 0.62, m["black" if k % 2 else "yellow"], bevel=0.035, seg=40))
    obs.append(cylinder("cap", (0, 0, 3.9), (0, 0, 4.2), 0.72, m["metal"], r1=0.45, seg=40, bevel=0.04))
    obs.append(cylinder("light", (0, 0, 4.2), (0, 0, 4.5), 0.26, m["reflector"], seg=24, bevel=0.08))
    return obs


def build():
    m = mats()
    groups = {f"tower{i}": tower(i, h, m) for i, h in enumerate((30, 45, 60, 75, 95, 115))}
    groups.update({f"tower{i}_lo": tower(i, h, m, False) for i, h in enumerate((30, 45, 60, 75, 95, 115))})
    groups.update({"lamp": lamp(m), "barrier": barrier(m), "tree0": tree(0, m), "tree1": tree(1, m), "arch": arch(m), "pillar": pillar(m)})
    return groups


def main():
    reset()
    groups = build()
    packed = {g: collect(obs) for g, obs in groups.items()}
    write_nsm(os.path.join(ROOT, "assets", "scenery.nsm"), packed)
    for g, (v, i) in packed.items():
        print(g, len(v), "вершин", len(i) // 3, "треугольников")
    if "--preview" in sys.argv:
        import render

        spots = {"tower2": (-30, -45), "tower3": (22, -55), "lamp": (-7, 0), "barrier": (-2, 3), "tree0": (3, -2), "tree1": (10, -5), "pillar": (8, 3), "arch": (0, -14)}
        bpy.context.view_layer.update()
        for name, obs in groups.items():
            for o in obs:
                if name in spots:
                    o.matrix_world = Matrix.Translation((*spots[name], 0)) @ o.matrix_world
                else:
                    o.hide_render = True
        render.studio((14, 42, 17), (-3, -18, 11), 32, 1400, 900)
        bpy.context.scene.render.filepath = os.path.abspath(sys.argv[sys.argv.index("--preview") + 1])
        bpy.ops.render.render(write_still=True)


if __name__ == "__main__":
    main()
