"""Helpers for building models with scripts, as `import shapes`. Meters, +Z up, the front faces -Y.

Every builder makes one named object with its origin at `location`, flat shaded, with one material.
"""

import math
import random

import bmesh
import bpy
from mathutils import Matrix, Vector


def color(value):
    """A color for a material from hex as a color picker shows it, such as "#8a5a2b"."""
    value = value.lstrip("#")
    parts = [int(value[i : i + 2], 16) / 255 for i in (0, 2, 4)]
    return tuple(c / 12.92 if c <= 0.04045 else ((c + 0.055) / 1.055) ** 2.4 for c in parts)


def material(name, base="#808080", metallic=0.0, roughness=0.7, alpha=1.0, glow=0.0):
    """Makes the material `name`, or changes it everywhere it is used. `glow` is how strongly it emits."""
    made = bpy.data.materials.get(name) or bpy.data.materials.new(name)
    rgb = color(base) if isinstance(base, str) else tuple(base)[:3]
    if made.node_tree is None:
        made.use_nodes = True
    node = next(n for n in made.node_tree.nodes if n.type == "BSDF_PRINCIPLED")
    node.inputs["Base Color"].default_value = (*rgb, 1)
    node.inputs["Metallic"].default_value = metallic
    node.inputs["Roughness"].default_value = roughness
    node.inputs["Alpha"].default_value = alpha
    node.inputs["Emission Color"].default_value = (*rgb, 1)
    node.inputs["Emission Strength"].default_value = glow
    # The same for Blender's solid view.
    made.diffuse_color = (*rgb, alpha)
    made.metallic = metallic
    made.roughness = roughness
    return made


def _object(name, bm, material_, location, rotation, parent, smooth, outward=True):
    if name in bpy.data.objects:
        bm.free()
        raise ValueError(f"there is a part {name} already; remove it first with shapes.remove")
    if outward:
        bmesh.ops.recalc_face_normals(bm, faces=bm.faces)
    # Baked in, so that the part's own rotation stays 0.
    bm.transform(Matrix.LocRotScale(None, _euler(rotation), None))
    for face in bm.faces:
        face.smooth = smooth
    mesh = bpy.data.meshes.new(name)
    bm.to_mesh(mesh)
    bm.free()
    made = bpy.data.objects.new(name, mesh)
    bpy.context.scene.collection.objects.link(made)
    if isinstance(material_, str):
        material_ = bpy.data.materials.get(material_) or material(material_)
    mesh.materials.append(material_ or material("Main"))
    made.location = location
    if parent is not None:
        attach(made, parent)
    return made


def _euler(degrees):
    from mathutils import Euler

    return Euler([math.radians(d) for d in degrees])


def attach(part, parent):
    """Hangs `part` under `parent` and leaves it where it is."""
    bpy.context.view_layer.update()
    place = part.matrix_world.copy()
    part.parent = parent
    part.matrix_parent_inverse = parent.matrix_world.inverted()
    part.matrix_world = place
    return part


def box(name, size, location=(0, 0, 0), material=None, rotation=(0, 0, 0), parent=None, bevel=0.0):
    """A box of `size` (x, y, z) around its location. Rotations are in degrees."""
    bm = bmesh.new()
    bmesh.ops.create_cube(bm, size=1)
    bmesh.ops.scale(bm, vec=Vector(size), verts=bm.verts)
    if bevel > 0:
        bmesh.ops.bevel(bm, geom=bm.edges[:], offset=bevel, segments=1, affect="EDGES")
    return _object(name, bm, material, location, rotation, parent, False)


def prism(name, radius, height, sides=8, top=None, location=(0, 0, 0), material=None, rotation=(0, 0, 0), parent=None, smooth=False):
    """A cylinder along Z around its location. `top` is the radius there; 0 makes a cone."""
    bm = bmesh.new()
    top = radius if top is None else top
    bmesh.ops.create_cone(bm, cap_ends=True, segments=sides, radius1=radius, radius2=top, depth=height)
    return _object(name, bm, material, location, rotation, parent, smooth)


def sphere(name, radius, segments=10, rings=6, scale=(1, 1, 1), location=(0, 0, 0), material=None, rotation=(0, 0, 0), parent=None, smooth=False):
    """A ball, or an egg with `scale`."""
    bm = bmesh.new()
    bmesh.ops.create_uvsphere(bm, u_segments=segments, v_segments=rings, radius=radius)
    bmesh.ops.scale(bm, vec=Vector(scale), verts=bm.verts)
    return _object(name, bm, material, location, rotation, parent, smooth)


def ring(name, radius, tube, sides=16, tube_sides=6, location=(0, 0, 0), material=None, rotation=(0, 0, 0), parent=None, smooth=False):
    """A torus around Z: a hoop, a handle, a rim."""
    turn = [2 * math.pi * i / tube_sides for i in range(tube_sides)]
    path = [2 * math.pi * i / sides for i in range(sides)]
    rows = [
        [((radius + math.cos(t) * tube) * math.cos(a), (radius + math.cos(t) * tube) * math.sin(a), math.sin(t) * tube) for t in turn]
        for a in path
    ]
    return _object(name, _skin(rows, True, True), material, location, rotation, parent, smooth)


def lathe(name, profile, sides=12, location=(0, 0, 0), material=None, rotation=(0, 0, 0), parent=None, smooth=False):
    """Turns `profile`, a list of (radius, z) from bottom to top, around Z: a vase, a pommel, a bell."""
    rows = []
    for radius, z in profile:
        radius = max(radius, 0)
        rows.append([(radius * math.cos(2 * math.pi * i / sides), radius * math.sin(2 * math.pi * i / sides), z) for i in range(sides)])
    return _object(name, _skin(rows, False, True), material, location, rotation, parent, smooth)


def tube(name, points, radius, sides=8, location=(0, 0, 0), material=None, rotation=(0, 0, 0), parent=None, smooth=False):
    """A pipe along `points`. `radius` is a number, or one for each point to taper it: a rope, a horn."""
    points = [Vector(p) for p in points]
    radii = list(radius) if hasattr(radius, "__len__") else [radius] * len(points)
    if len(points) < 2 or len(radii) != len(points):
        raise ValueError("a tube takes two points or more, and one radius or as many as points")
    rows, side = [], None
    for at, point in enumerate(points):
        along = (points[min(at + 1, len(points) - 1)] - points[max(at - 1, 0)]).normalized()
        # Carried along the path, so that the pipe doesn't twist.
        side = side - along * side.dot(along) if side is not None else along.orthogonal()
        if side.length < 1e-6:
            side = along.orthogonal()
        side.normalize()
        up = along.cross(side)
        turns = [2 * math.pi * i / sides for i in range(sides)]
        rows.append([point + (side * math.cos(t) + up * math.sin(t)) * radii[at] for t in turns])
    return _object(name, _skin(rows, False, True), material, location, rotation, parent, smooth)


def plate(name, outline, thickness, location=(0, 0, 0), material=None, rotation=(0, 0, 0), parent=None):
    """An `outline` of (x, z) points seen from the front, `thickness` deep along Y: a blade, a sign, a wing."""
    half = thickness / 2
    bm = bmesh.new()
    front = [bm.verts.new((x, -half, z)) for x, z in outline]
    back = [bm.verts.new((x, half, z)) for x, z in outline]
    bm.faces.new(front)
    bm.faces.new(back[::-1])
    for i in range(len(outline)):
        j = (i + 1) % len(outline)
        bm.faces.new((front[j], front[i], back[i], back[j]))
    return _object(name, bm, material, location, rotation, parent, False)


def mesh(name, points, faces, location=(0, 0, 0), material=None, rotation=(0, 0, 0), parent=None, smooth=False):
    """Any shape from points and faces, which are tuples of indices into them."""
    bm = bmesh.new()
    made = [bm.verts.new(p) for p in points]
    for face in faces:
        bm.faces.new([made[i] for i in face])
    return _object(name, bm, material, location, rotation, parent, smooth)


def _skin(rows, closed_path, closed_ring):
    """Faces between rows of points, with the ends capped unless the path is closed."""
    bm = bmesh.new()
    made = [[bm.verts.new(p) for p in row] for row in rows]
    count = len(made) if closed_path else len(made) - 1
    for r in range(count):
        a, b = made[r], made[(r + 1) % len(made)]
        for i in range(len(a) if closed_ring else len(a) - 1):
            j = (i + 1) % len(a)
            bm.faces.new((a[i], a[j], b[j], b[i]))
    if not closed_path:
        bm.faces.new(made[0][::-1])
        bm.faces.new(made[-1])
    # Points on the axis fall together.
    bmesh.ops.remove_doubles(bm, verts=bm.verts, dist=1e-6)
    return bm


def part(name):
    """The part of this name."""
    found = bpy.data.objects.get(name)
    if found is None:
        raise KeyError(f"there is no part {name}")
    return found


def remove(name):
    """Deletes a part. What hangs under it stays where it is."""
    gone = part(name)
    for child in list(gone.children):
        place = child.matrix_world.copy()
        child.parent = None
        child.matrix_world = place
    data = gone.data
    bpy.data.objects.remove(gone)
    if data is not None and data.users == 0 and isinstance(data, bpy.types.Mesh):
        bpy.data.meshes.remove(data)


def mirror(source, name, axis="x"):
    """A copy of a part on the other side of the model's middle."""
    if name in bpy.data.objects:
        raise ValueError(f"there is a part {name} already; remove it first with shapes.remove")
    bpy.context.view_layer.update()
    flip = Matrix.Diagonal([-1 if a == axis else 1 for a in "xyz"] + [1])
    made = source.copy()
    made.data = source.data.copy()
    made.name = made.data.name = name
    bpy.context.scene.collection.objects.link(made)
    place = source.matrix_world.copy()
    made.parent = None
    target = Matrix.Translation(flip @ place.translation)
    made.data.transform(target.inverted() @ flip @ place)
    made.data.flip_normals()
    made.matrix_world = target
    if source.parent is not None:
        attach(made, source.parent)
    return made


def jitter(part, amount, seed=1):
    """Moves each point a little, for stone, cloth and other things no machine made."""
    dice = random.Random(seed)
    for vertex in part.data.vertices:
        vertex.co += Vector([dice.uniform(-amount, amount) for _ in range(3)])
    part.data.update()
    return part
