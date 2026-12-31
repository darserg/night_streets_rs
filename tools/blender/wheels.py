"""Сменные колёса (стили Disc и Turbine): `assets/wheels.nsm`.

    python tools/blender/wheels.py
(нужен Blender 4.2+ или `pip install bpy`). Кузова берутся из готовых моделей,
см. import_models.py.
"""
import math
import os
import sys

ROOT = os.path.abspath(os.path.join(os.path.dirname(__file__), "..", ".."))
sys.path.insert(0, os.path.dirname(os.path.abspath(__file__)))
from common import *  # noqa: E402,F403


# ------------------------------- колёса -------------------------------

def lathe(name, profile, mats, seg=96):
    """Тело вращения вокруг оси X. profile: [(x, радиус, материал)]."""
    bm = bmesh.new()
    rings = []
    for x, r, _ in profile:
        rings.append([bm.verts.new((x, math.sin(2 * math.pi * k / seg) * r, math.cos(2 * math.pi * k / seg) * r)) for k in range(seg)])
    for i in range(len(profile) - 1):
        for k in range(seg):
            j = (k + 1) % seg
            f = bm.faces.new((rings[i][k], rings[i][j], rings[i + 1][j], rings[i + 1][k]))
            f.material_index = profile[i][2]
    bmesh.ops.recalc_face_normals(bm, faces=bm.faces)
    ob = obj_from_bm(name, bm, mats)
    shade(ob, 38)
    return ob


def prism(name, pts, x0, x1, mat, bevel=0.012):
    """Выдавленный по X многоугольник в плоскости колеса (y, z)."""
    bm = bmesh.new()
    a = [bm.verts.new((x0, y, z)) for y, z in pts]
    b = [bm.verts.new((x1, y, z)) for y, z in pts]
    bm.faces.new(a)
    bm.faces.new(b)
    for k in range(len(pts)):
        j = (k + 1) % len(pts)
        bm.faces.new((a[k], a[j], b[j], b[k]))
    bmesh.ops.recalc_face_normals(bm, faces=bm.faces)
    ob = obj_from_bm(name, bm, [mat])
    modifier(ob, "BEVEL", width=bevel, segments=2, limit_method="ANGLE")
    shade(ob, 45)
    return ob


def polar(a, r):
    return (math.sin(a) * r, math.cos(a) * r)


def build_wheel(style):
    """Колесо радиуса 1 (по y/z), ширина как в метрах; наружная сторона +X."""
    hw = 0.115
    tire = material(TIRE, (0.05, 0.05, 0.06))
    wall = material(TIRE, (0.075, 0.075, 0.082))
    rim = material(RIM, (1, 1, 1), RIMC)
    rim_dark = material(RIM, (0.55, 0.55, 0.55), RIMC)
    steel = material(RIM, (0.42, 0.43, 0.46))
    iron = material(PLASTIC, (0.05, 0.05, 0.06))
    caliper = material(PAINT, (0.75, 0.07, 0.035))
    chrome = material(RIM, (0.75, 0.76, 0.80))
    obs = []
    # покрышка: боковины, скруглённые плечи, четыре канавки протектора
    prof = [(-hw, 0.70, 0), (-hw - 0.012, 0.80, 0), (-hw - 0.010, 0.86, 1), (-hw - 0.006, 0.875, 0), (-hw, 0.94, 0), (-hw * 0.86, 0.985, 0)]
    for g in (-0.55, -0.18, 0.18, 0.55):
        prof += [(hw * g - 0.008, 1.0, 0), (hw * g - 0.005, 0.962, 0), (hw * g + 0.005, 0.962, 0), (hw * g + 0.008, 1.0, 0)]
    prof += [(hw * 0.86, 0.985, 0), (hw, 0.94, 0), (hw + 0.006, 0.875, 1), (hw + 0.010, 0.86, 0), (hw + 0.012, 0.80, 0), (hw, 0.70, 0)]
    obs.append(lathe("tire", prof, [tire, wall], 128))
    # боковые шашки протектора
    for k in range(56):
        a = 2 * math.pi * k / 56
        for side in (-1, 1):
            ob = box("tread", (0, 0, 0), (0.038, 0.022, 0.030), tire)
            ob.matrix_world = Matrix.Rotation(-a, 4, "X") @ Matrix.Translation((side * hw * 0.80, 0, 0.978)) @ Matrix.Rotation(side * 0.45, 4, "Z")
            obs.append(ob)
    # обод с бортом и глубокой "бочкой"
    obs.append(lathe("barrel", [(hw, 0.70, 0), (hw + 0.014, 0.69, 0), (hw + 0.014, 0.655, 0), (hw - 0.02, 0.63, 0), (-0.06, 0.60, 0), (-hw, 0.66, 0), (-hw, 0.70, 0)], [rim]))
    # тормоз: вентилируемый диск и суппорт
    obs.append(lathe("rotor", [(-0.04, 0.20, 0), (-0.04, 0.55, 0), (-0.02, 0.55, 0), (-0.02, 0.22, 0), (0.0, 0.20, 0)], [steel]))
    for k in range(30):
        y, z = polar(2 * math.pi * k / 30, 0.45 if k % 2 else 0.36)
        obs.append(cylinder("drill", (-0.021, y, z), (-0.017, y, z), 0.022, iron, seg=10))
    arc = [polar(math.radians(a), 0.585) for a in range(-118, -57, 10)] + [polar(math.radians(a), 0.40) for a in range(-58, -119, -10)]
    obs.append(prism("caliper", arc, -0.05, 0.035, caliper, 0.02))
    face = hw - 0.012
    if style == 3:  # стальной диск грузовика
        obs.append(lathe("dish", [(face - 0.03, 0.64, 0), (face, 0.52, 0), (face - 0.05, 0.40, 0), (face - 0.02, 0.24, 0), (face + 0.03, 0.20, 0), (face + 0.04, 0.0001, 0)], [steel]))
        for k in range(10):
            y, z = polar(2 * math.pi * k / 10, 0.47)
            obs.append(cylinder("hole", (face - 0.03, y, z), (face - 0.005, y, z), 0.055, iron, seg=16))
        nuts = 10
    else:
        if style == 0:  # литой диск с пятью "окнами"
            for k in range(5):
                a = 2 * math.pi * k / 5
                pts = [polar(a - 0.42, 0.14), polar(a - 0.40, 0.34), polar(a - 0.53, 0.645), polar(a - 0.25, 0.655), polar(a, 0.655), polar(a + 0.25, 0.655), polar(a + 0.53, 0.645), polar(a + 0.40, 0.34), polar(a + 0.42, 0.14)]
                obs.append(prism("slab", pts, face - 0.038, face - 0.002, rim, 0.018))
        elif style == 1:  # пять сдвоенных спиц
            for k in range(5):
                a = 2 * math.pi * k / 5
                for s in (-1, 1):
                    pts = [polar(a + s * 0.10, 0.15), polar(a + s * 0.42, 0.17), polar(a + s * 0.20, 0.655), polar(a + s * 0.085, 0.655)]
                    obs.append(prism("spoke", pts, face - 0.045, face, rim, 0.012))
        else:  # турбина: пятнадцать закрученных лопаток
            for k in range(15):
                a = 2 * math.pi * k / 15
                pts = [polar(a, 0.15), polar(a + 0.13, 0.34), polar(a + 0.36, 0.52), polar(a + 0.60, 0.655), polar(a + 0.74, 0.655), polar(a + 0.52, 0.50), polar(a + 0.33, 0.32), polar(a + 0.30, 0.15)]
                obs.append(prism("blade", pts, face - 0.04, face - 0.004, rim, 0.008))
        obs.append(lathe("hub", [(face - 0.05, 0.24, 0), (face - 0.005, 0.22, 0), (face + 0.004, 0.17, 0), (face + 0.006, 0.0001, 0)], [rim_dark], 64))
        obs.append(lathe("cap", [(face + 0.004, 0.085, 0), (face + 0.018, 0.075, 0), (face + 0.024, 0.045, 0), (face + 0.026, 0.0001, 0)], [chrome], 48))
        nuts = 5
        # болты по кромке обода и вентиль
        for k in range(30):
            y, z = polar(2 * math.pi * (k + 0.5) / 30, 0.672)
            obs.append(cylinder("rivet", (hw + 0.010, y, z), (hw + 0.022, y, z), 0.011, chrome, seg=8))
        y, z = polar(0.35, 0.615)
        obs.append(cylinder("valve", (face - 0.01, y, z), (face + 0.03, y, z), 0.016, iron, seg=10))
    for k in range(nuts):
        y, z = polar(2 * math.pi * (k + 0.5) / nuts, 0.135 if style != 3 else 0.29)
        obs.append(cylinder("nut", (face - 0.005, y, z), (face + 0.020, y, z), 0.028, chrome, seg=6, bevel=0.005))
    return obs


def main():
    reset()
    wheels = {f"wheel{s}": build_wheel(s) for s in range(4)}
    packed = {g: collect(obs) for g, obs in wheels.items()}
    write_nsm(os.path.join(ROOT, "assets", "wheels.nsm"), packed)
    print({g: (len(v), len(i) // 3) for g, (v, i) in packed.items()})


if __name__ == "__main__":
    main()
