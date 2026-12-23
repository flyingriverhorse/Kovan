"""Kovan's icon, modelled and rendered with Blender (pip install bpy).

python3 icon.py SIZE SAMPLES OUT.png [small]     "small" is the drawing for 16 to 32 pixels
"""
import math
import sys

import bpy

bpy.ops.wm.read_factory_settings(use_empty=True)
scene = bpy.context.scene


def linear(code):
    return [((c / 255 + 0.055) / 1.055) ** 2.4 if c > 10 else c / 255 / 12.92 for c in bytes.fromhex(code)] + [1]


def rounded(corners, radius, steps=14):
    """The outline of a polygon with round corners."""
    out, count = [], len(corners)
    for i, (x, y) in enumerate(corners):
        r = radius[i] if isinstance(radius, (list, tuple)) else radius
        ax, ay = corners[i - 1]
        bx, by = corners[(i + 1) % count]
        a, b = math.hypot(ax - x, ay - y), math.hypot(bx - x, by - y)
        ux, uy, vx, vy = (ax - x) / a, (ay - y) / a, (bx - x) / b, (by - y) / b
        half = math.acos(max(-1, min(1, ux * vx + uy * vy))) / 2
        cut = r / math.tan(half)
        mx, my = ux + vx, uy + vy
        m = math.hypot(mx, my)
        far = r / math.sin(half)
        cx, cy = x + mx / m * far, y + my / m * far
        start = math.atan2(y + uy * cut - cy, x + ux * cut - cx)
        end = math.atan2(y + vy * cut - cy, x + vx * cut - cx)
        turn = (end - start + math.pi) % (2 * math.pi) - math.pi
        out += [(cx + r * math.cos(start + turn * s / steps), cy + r * math.sin(start + turn * s / steps)) for s in range(steps + 1)]
    return out


def hexagon(size):
    return [(size * math.cos(math.radians(90 + 60 * i)), size * math.sin(math.radians(90 + 60 * i))) for i in range(6)]


def solid(name, outlines, half, bevel, z, material):
    """Flat outlines (the second one is a hole) as a body with soft edges."""
    curve = bpy.data.curves.new(name, "CURVE")
    curve.dimensions, curve.fill_mode = "2D", "BOTH"
    curve.extrude, curve.bevel_depth, curve.bevel_resolution, curve.offset = half - bevel, bevel, 10, -bevel
    for outline in outlines:
        line = curve.splines.new("POLY")
        line.points.add(len(outline) - 1)
        for point, (x, y) in zip(line.points, outline):
            point.co = (x, y, 0, 1)
        line.use_cyclic_u = True
    body = bpy.data.objects.new(name, curve)
    body.location.z = z
    curve.materials.append(material)
    scene.collection.objects.link(body)
    return body


def material(name, color, rough, **more):
    made = bpy.data.materials.new(name)
    made.use_nodes = True
    node = made.node_tree.nodes["Principled BSDF"]
    node.inputs["Base Color"].default_value = linear(color)
    node.inputs["Roughness"].default_value = rough
    for key, value in more.items():
        node.inputs[key.replace("_", " ")].default_value = value
    return made


def ramp(made, low, high, bottom=-1.0, top=1.0):
    """The colour runs from `low` at the bottom to `high` at the top."""
    tree = made.node_tree
    place, split, scale, mix = (tree.nodes.new(k) for k in ("ShaderNodeTexCoord", "ShaderNodeSeparateXYZ", "ShaderNodeMapRange", "ShaderNodeValToRGB"))
    scale.inputs["From Min"].default_value, scale.inputs["From Max"].default_value = bottom, top
    mix.color_ramp.elements[0].color, mix.color_ramp.elements[1].color = linear(low), linear(high)
    tree.links.new(place.outputs["Object"], split.inputs[0])
    tree.links.new(split.outputs["Y"], scale.inputs["Value"])
    tree.links.new(scale.outputs[0], mix.inputs[0])
    tree.links.new(mix.outputs[0], tree.nodes["Principled BSDF"].inputs["Base Color"])


honey = material("honey", "F2A81D", 0.3, Coat_Weight=0.28, Coat_Roughness=0.06, Coat_Tint=linear("FFD98A"), Specular_Tint=linear("FFC45A"))
ramp(honey, "F08A00", "FFCB2E")
night = material("night", "15181C", 0.35, Coat_Weight=0.5, Coat_Roughness=0.15)
ramp(night, "0C0E11", "262B33")
cream = material("cream", "FFF8E8", 0.3, Coat_Weight=0.6, Coat_Roughness=0.1)


def mark(small=False):
    """The hexagon with the pointer in it. Returns its three bodies."""
    ring = solid("ring", [rounded(hexagon(1.0), 0.20), rounded(hexagon(0.70), 0.10)], 0.23, 0.08, 0, honey)
    well = solid("well", [rounded(hexagon(0.76), 0.10)], 0.05, 0.01, -0.12, night)

    # The pointer: tip up and left, its middle on the middle of the cell.
    arrow = [(0, 0), (0, -1.0), (0.235, -0.79), (0.385, -1.13), (0.565, -1.05), (0.42, -0.72), (0.73, -0.70)]
    grow, dx, dy = (1.0, -0.315, 0.56) if small else (0.86, -0.275, 0.485)
    arrow = [(x * grow + dx, y * grow + dy) for x, y in arrow][::-1]
    pointer = solid("pointer", [rounded(arrow, [0.055, 0.02, 0.045, 0.045, 0.02, 0.055, 0.06])], 0.10, 0.04, 0.10, cream)
    return ring, well, pointer


def lamp(name, place, size, power, color="FFFFFF"):
    light = bpy.data.lights.new(name, "AREA")
    light.shape, light.size, light.energy, light.color = "DISK", size, power, linear(color)[:3]
    body = bpy.data.objects.new(name, light)
    body.location = place
    body.rotation_euler = (-__import__("mathutils").Vector(place)).to_track_quat("-Z", "Y").to_euler()
    scene.collection.objects.link(body)


def surroundings(strength=0.6):
    """What is reflected: pale above, amber below."""
    world = bpy.data.worlds.new("world")
    world.use_nodes = True
    tree = world.node_tree
    place, split, mix = (tree.nodes.new(k) for k in ("ShaderNodeTexCoord", "ShaderNodeSeparateXYZ", "ShaderNodeValToRGB"))
    mix.color_ramp.elements[0].color, mix.color_ramp.elements[1].color = linear("6E3000"), linear("D2CCC2")
    mix.color_ramp.elements[0].position, mix.color_ramp.elements[1].position = 0.3, 0.6
    tree.links.new(place.outputs["Generated"], split.inputs[0])
    shift = tree.nodes.new("ShaderNodeMapRange")
    shift.inputs["From Min"].default_value, shift.inputs["From Max"].default_value = -1, 1
    tree.links.new(split.outputs["Y"], shift.inputs["Value"])
    tree.links.new(shift.outputs[0], mix.inputs[0])
    tree.links.new(mix.outputs[0], tree.nodes["Background"].inputs[0])
    tree.nodes["Background"].inputs[1].default_value = strength
    scene.world = world


def render(width, height, samples, out, clear=True):
    scene.render.engine = "CYCLES"
    scene.cycles.samples, scene.cycles.use_denoising = samples, True
    scene.render.film_transparent = clear
    scene.render.resolution_x, scene.render.resolution_y = width, height
    scene.view_settings.view_transform = "Standard"
    scene.render.image_settings.file_format, scene.render.image_settings.color_mode = "PNG", "RGBA"
    scene.render.filepath = out
    bpy.ops.render.render(write_still=True)


if __name__ == "__main__":
    small = "small" in sys.argv
    mark(small)
    lamp("key", (-2.2, 3.2, 4.2), 2.0, 240, "FFFAF2")
    lamp("fill", (3.5, -0.5, 4.0), 4.0, 60, "FFF0D8")
    surroundings()
    camera = bpy.data.objects.new("camera", bpy.data.cameras.new("camera"))
    camera.data.type, camera.data.ortho_scale = "ORTHO", 2.12
    tilt = math.radians(0 if small else 14)
    camera.location = (0, -6 * math.sin(tilt), 6 * math.cos(tilt))
    camera.rotation_euler = (tilt, 0, 0)
    scene.collection.objects.link(camera)
    scene.camera = camera
    size = int(sys.argv[1])
    render(size, size, int(sys.argv[2]), sys.argv[3])
