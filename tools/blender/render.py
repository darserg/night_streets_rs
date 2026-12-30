"""Превью моделей в Cycles:  python tools/blender/render.py <выход.png> [id ...]"""
import json
import math
import os
import sys

sys.path.insert(0, os.path.dirname(os.path.abspath(__file__)))
import cars  # noqa: E402
from common import *  # noqa: E402,F403


def studio(cam_pos, target, lens, w, h, samples=24):
    sc = bpy.context.scene
    sc.render.engine = "CYCLES"
    sc.cycles.samples = samples
    sc.cycles.use_denoising = True
    sc.render.resolution_x, sc.render.resolution_y = w, h
    world = bpy.data.worlds.new("w")
    sc.world = world
    world.use_nodes = True
    bg = world.node_tree.nodes["Background"]
    bg.inputs["Color"].default_value = (0.22, 0.24, 0.3, 1)
    cam = bpy.data.objects.new("cam", bpy.data.cameras.new("cam"))
    cam.data.lens = lens
    cam.location = cam_pos
    cam.rotation_euler = (Vector(target) - Vector(cam_pos)).to_track_quat("-Z", "Y").to_euler()
    sc.collection.objects.link(cam)
    sc.camera = cam
    for loc, power, size in (((6, 4, 7), 900, 5), ((-8, -3, 4), 400, 4), ((0, -9, 6), 300, 6)):
        light = bpy.data.objects.new("l", bpy.data.lights.new("l", "AREA"))
        light.data.energy, light.data.size = power, size
        light.location = loc
        light.rotation_euler = (-Vector(loc)).to_track_quat("-Z", "Y").to_euler()
        sc.collection.objects.link(light)


def main():
    out, ids = sys.argv[1], sys.argv[2:]
    reset()
    data = json.load(open(os.path.join(cars.ROOT, "target", "blender", "cars.json")))
    cols = 2
    for i, cid in enumerate(ids):
        spec = data[cid]
        groups = cars.build_car(cid, spec)
        off = Vector(((i % cols) * 5.4, -(i // cols) * 4.2, 0))
        obs = list(groups["body"])
        for name, extra in groups.items():
            if name != "body":
                for o in extra:
                    o.hide_render = True
        for z in ((1.6, -1.6) if cid == "van" else (2.4, -1.6, -2.6) if cid == "truck" else (spec["wb"] / 2, -spec["wb"] / 2)):
            half = {"van": 0.87, "truck": 1.1}.get(cid, 0.79)
            for sx in (-1, 1):
                for o in cars.build_wheel(3 if cid == "truck" else 1):
                    o.matrix_world = Matrix.Translation((sx * half, z, spec["r"])) @ Matrix.Diagonal((sx, spec["r"], spec["r"], 1)) @ o.matrix_world
                    for s in o.material_slots:
                        if "_t2_" in s.material.name:
                            s.material = material(RIM, (0.75, 0.76, 0.8))
                    obs.append(o)
        turn = Matrix.Translation(off) @ Matrix.Rotation(math.radians(-32), 4, "Z")
        bpy.context.view_layer.update()
        for o in obs:
            o.matrix_world = turn @ o.matrix_world
        for o in bpy.context.scene.collection.objects:
            if o.get("helper") and not o.get("moved"):
                o.matrix_world = turn @ o.matrix_world
                o["moved"] = True
    bm = bmesh.new()
    bmesh.ops.create_grid(bm, x_segments=1, y_segments=1, size=60)
    obj_from_bm("floor", bm, [material(PLASTIC, (0.18, 0.18, 0.2))])
    rows = (len(ids) + 1) // 2
    mid = Vector(((cols - 1) * 2.7, -(rows - 1) * 2.1, 0.4))
    dist = 1.0 + rows * 0.62
    studio(mid + Vector((0, 8.2, 4.8)) * dist * 0.72, mid, 50, 1400, 420 * max(rows, 2))
    bpy.context.scene.render.filepath = os.path.abspath(out)
    bpy.ops.render.render(write_still=True)


if __name__ == "__main__":
    main()
