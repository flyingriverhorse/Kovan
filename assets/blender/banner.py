"""The picture behind the title in README.md: python3 banner.py WIDTH HEIGHT SAMPLES OUT.png

The words come from banner.html, photographed with a browser at 1600 x 600 with ban.png beside it."""
import math
import random
import sys

import bpy
from mathutils import Vector

from icon import hexagon, honey, lamp, mark, material, render, rounded, scene, solid, surroundings

random.seed(11)
wax = material("wax", "1B1F25", 0.42, Coat_Weight=0.25, Coat_Roughness=0.2)
deep = material("deep", "111317", 0.5)
pool = material("pool", "FFAE12", 0.08, Transmission_Weight=0.35, IOR=1.48, Emission_Strength=0.12)
pool.node_tree.nodes["Principled BSDF"].inputs["Emission Color"].default_value = (1, 0.33, 0.01, 1)

SIDE = 1.04  # from the middle of a cell to its corner, with the gap
hero = (0, 0)
filled = {(1, 0), (-1, 1), (2, -2), (0, -2), (3, 1), (-2, -1), (4, -1), (-5, 0), (1, 3)}
for row in range(-6, 9):
    for column in range(-14, 11):
        x, y = SIDE * math.sqrt(3) * (column + row / 2), SIDE * 1.5 * row
        if abs(x) > 15:
            continue
        far = math.hypot(x, y)
        if (column, row) == hero:
            for part in mark():
                part.location.z += 0.42
            solid("floor", [rounded(hexagon(1.0), 0.16, 6)], 0.3, 0.06, -0.45, deep)
            continue
        z = random.uniform(-0.28, 0.12) - 0.012 * far
        outer, inner = rounded(hexagon(1.0), 0.16, 6), rounded(hexagon(0.74), 0.09, 6)
        ring = solid("cell", [outer, inner], 0.3, 0.06, z, wax)
        ring.location.x, ring.location.y = x, y
        full = (column, row) in filled
        inside = solid("inside", [rounded(hexagon(0.78), 0.09, 6)], 0.1, 0.05 if full else 0.01, z + (0.08 if full else -0.18), pool if full else deep)
        inside.location.x, inside.location.y = x, y

lamp("key", (-5, 6, 7), 3.5, 800, "FFF4E2")
lamp("rim", (7, 5, 3), 3, 700, "FFB650")
lamp("low", (0, -6, 3), 3, 160, "FFD9A0")
surroundings(0.12)

camera = bpy.data.objects.new("camera", bpy.data.cameras.new("camera"))
camera.data.lens = 43
camera.location = (-2.9, -7.6, 9.4)
look = Vector((-2.75, 0.1, 0.2))
camera.rotation_euler = (look - camera.location).to_track_quat("-Z", "Y").to_euler()
camera.data.dof.use_dof, camera.data.dof.aperture_fstop = True, 1.6
camera.data.dof.focus_distance = (Vector((0, 0, 0.6)) - camera.location).length
scene.collection.objects.link(camera)
scene.camera = camera
render(int(sys.argv[1]), int(sys.argv[2]), int(sys.argv[3]), sys.argv[4], clear=False)
