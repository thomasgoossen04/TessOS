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
    if smooth is not None:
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


# What a part is for


def mark(part, **what):
    """Says what a part is for: `floats=True` when nothing has to hold it up, such as a ship in flight or a cloud,
    `set=True` for a room or ground around the models, which a camera doesn't have to show whole, and
    `lettering=True` for writing, which drawings keep readable."""
    known = {"floats", "set", "lettering"}
    if set(what) - known:
        raise ValueError(f"a part is marked with {', '.join(sorted(known))}")
    for name, value in what.items():
        if value:
            part[name] = True
        elif name in part:
            del part[name]
    return part


# Hulls


def loft(name, sections, location=(0, 0, 0), material=None, rotation=(0, 0, 0), parent=None, smooth=False, around=1, along=1):
    """A hull through `sections`, each a ring of as many (x, y, z) points, with its ends closed: a ship, a wing, a shoe.

    Flat, its quads are split so that every facet is a plane, and facets in one plane become one. `smooth` rounds it
    through the points: `around` and `along` say into how many steps each span is divided.
    """
    rows = [[Vector(p) for p in ring] for ring in sections]
    if len(rows) < 2 or len(rows[0]) < 3 or any(len(row) != len(rows[0]) for row in rows):
        raise ValueError("a loft takes two sections or more, each with the same number of points, three or more")
    if smooth and around > 1:
        rows = [_through(row, around, True) for row in rows]
    if smooth and along > 1:
        columns = [_through([row[i] for row in rows], along, False) for i in range(len(rows[0]))]
        rows = [list(row) for row in zip(*columns)]
    bm = _skin(rows, False, True)
    if not smooth:
        _flatten(bm)
    made = _object(name, bm, material, location, rotation, parent, smooth)
    return sharpen(made) if smooth else made


def _through(points, steps, closed):
    """More points on a smooth line through `points`."""
    count = len(points)
    get = (lambda i: points[i % count]) if closed else (lambda i: points[max(0, min(count - 1, i))])
    out = []
    for i in range(count if closed else count - 1):
        a, b, c, d = get(i - 1), get(i), get(i + 1), get(i + 2)
        for step in range(steps):
            t = step / steps
            out.append((2 * b + (c - a) * t + (2 * a - 5 * b + 4 * c - d) * t * t + (3 * b - a - 3 * c + d) * t**3) / 2)
    return out if closed else out + [points[-1].copy()]


def _flatten(bm):
    """Splits what isn't flat and joins what is."""
    bent = [f for f in bm.faces if len(f.verts) > 3 and any(abs((v.co - f.verts[0].co).dot(f.normal)) > 1e-5 for v in f.verts)]
    bm.normal_update()
    bmesh.ops.triangulate(bm, faces=bent, quad_method="SHORT_EDGE")
    bmesh.ops.dissolve_limit(bm, angle_limit=math.radians(1), verts=bm.verts, edges=bm.edges)


def sharpen(part, degrees=30):
    """Shades a part smoothly, except over edges that turn by more than `degrees`."""
    part.data.polygons.foreach_set("use_smooth", [True] * len(part.data.polygons))
    part.data.set_sharp_from_angle(angle=math.radians(degrees))
    return part


# Parts that change each other


def _baked(part):
    """The mesh of a part as it shows, in the world."""
    bpy.context.view_layer.update()
    shown = part.evaluated_get(bpy.context.evaluated_depsgraph_get())
    mesh = bpy.data.meshes.new_from_object(shown)
    mesh.transform(part.matrix_world)
    if part.matrix_world.determinant() < 0:
        mesh.flip_normals()
    return mesh


def _combine(part, other, how):
    """Changes the mesh of `part` by the shape of `other`, which stays as it is."""
    bpy.context.view_layer.update()
    change = part.modifiers.new("change", "BOOLEAN")
    change.operation, change.object, change.solver = how, other, "EXACT"
    change.use_self = True
    bpy.context.view_layer.update()
    mesh = bpy.data.meshes.new_from_object(part.evaluated_get(bpy.context.evaluated_depsgraph_get()))
    part.modifiers.remove(change)
    if not mesh.polygons:
        raise ValueError(f"nothing is left of {part.name}")
    bm = bmesh.new()
    bm.from_mesh(mesh)
    bmesh.ops.remove_doubles(bm, verts=bm.verts, dist=1e-6)
    bmesh.ops.dissolve_degenerate(bm, edges=bm.edges, dist=1e-6)
    bm.to_mesh(mesh)
    bm.free()
    old, mesh.name = part.data, part.data.name
    part.data = mesh
    if old.users == 0:
        bpy.data.meshes.remove(old)
    return part


def _each(tools):
    return list(tools) if isinstance(tools, (list, tuple)) else [tools]


def cut(part, tools, keep=False):
    """Takes the shape of `tools`, a part or a list of them, out of a part: a window, a hatch, a groove. The tools are
    gone after it, unless you `keep` them. The cut surface gets their material."""
    for tool in _each(tools):
        _combine(part, tool, "DIFFERENCE")
        if not keep:
            remove(tool.name)
    return part


def join(part, tools):
    """Makes one closed part out of a part and others that overlap it."""
    for tool in _each(tools):
        _combine(part, tool, "UNION")
        remove(tool.name)
    return part


def merge(name, parts):
    """Puts small parts together in one, without changing their shapes: rivets, pipes, the clutter of a machine. Each
    keeps its material, and the first one's parent holds them all."""
    parts = list(parts)
    above, bm, materials = parts[0].parent, bmesh.new(), []
    for piece in parts:
        mesh = _baked(piece)
        slots = []
        for material_ in mesh.materials:
            if material_ not in materials:
                materials.append(material_)
            slots.append(materials.index(material_))
        for polygon in mesh.polygons:
            polygon.material_index = slots[polygon.material_index] if slots else 0
        bm.from_mesh(mesh)
        bpy.data.meshes.remove(mesh)
    for piece in parts:
        remove(piece.name)
    made = _object(name, bm, materials[0] if materials else None, (0, 0, 0), (0, 0, 0), None, None, False)
    for material_ in materials[1:]:
        made.data.materials.append(material_)
    _centre(made)
    return attach(made, above) if above is not None else made


# Surfaces


DIRECTIONS = {
    "top": (0, 0, 1),
    "bottom": (0, 0, -1),
    "front": (0, -1, 0),
    "back": (0, 1, 0),
    "left": (1, 0, 0),
    "right": (-1, 0, 0),
}


def _facing(side):
    """A frame that looks at a side of a model: to the right, up, and toward who looks."""
    try:
        out = Vector(DIRECTIONS[side])
    except KeyError:
        raise ValueError(f"a side is {', '.join(DIRECTIONS)}") from None
    up = Vector((0, 0, 1)) if abs(out.z) < 0.5 else Vector((0, out.z, 0))
    return Matrix((up.cross(out), up, out)).transposed()


def _flat_axes(side):
    """Which two of x, y and z an outline on this side is given in."""
    return {"top": (0, 1), "bottom": (0, 1), "front": (0, 2), "back": (0, 2), "left": (1, 2), "right": (1, 2)}[side]


def _offset(part, out):
    """A closed copy of a part that is `out` larger on all sides."""
    mesh = _baked(part)
    made = bpy.data.objects.new("offset", mesh)
    bpy.context.scene.collection.objects.link(made)
    bm = bmesh.new()
    bm.from_mesh(mesh)
    bmesh.ops.remove_doubles(bm, verts=bm.verts, dist=1e-5)
    bm.normal_update()
    moved = []
    for v in bm.verts:
        # As far as the faces around it need to move by `out`, and not much more at a sharp point.
        normal = v.normal
        lean = min((normal.dot(f.normal) for f in v.link_faces), default=1)
        moved.append((v, v.co + normal * out / max(lean, 0.45)))
    for v, place in moved:
        v.co = place
    bm.to_mesh(mesh)
    bm.free()
    return made


def _sheet(outline, side, chamfer):
    """The corners of an outline, cut off by `chamfer`."""
    points = [Vector(p).to_2d() for p in outline]
    if len(points) < 3:
        raise ValueError("an outline takes three points or more")
    if chamfer <= 0:
        return points
    out = []
    for i, at in enumerate(points):
        before, after = points[i - 1], points[(i + 1) % len(points)]
        off = min(chamfer, 0.3 * min((before - at).length, (after - at).length))
        out += [at + (before - at).normalized() * off, at + (after - at).normalized() * off]
    return out


def _tool(outline, side, low, high):
    """A solid with this outline as a side shows it, from `low` to `high` along the side's direction."""
    a, b = _flat_axes(side)
    deep = ({0, 1, 2} - {a, b}).pop()
    sign = sum(DIRECTIONS[side])
    bm = bmesh.new()
    rows = []
    for depth in (low, high):
        row = []
        for p in outline:
            at = [0, 0, 0]
            at[a], at[b], at[deep] = p[0], p[1], depth * sign
            row.append(bm.verts.new(at))
        rows.append(row)
    bm.faces.new(rows[0][::-1])
    bm.faces.new(rows[1])
    for i in range(len(outline)):
        j = (i + 1) % len(outline)
        bm.faces.new((rows[0][i], rows[0][j], rows[1][j], rows[1][i]))
    bmesh.ops.triangulate(bm, faces=[f for f in bm.faces if len(f.verts) > 4])
    bmesh.ops.recalc_face_normals(bm, faces=bm.faces)
    return bm


def _reach(part, side):
    """How far a part goes along the direction of a side: its middle and its outer end."""
    out = Vector(DIRECTIONS[side])
    bpy.context.view_layer.update()
    ends = [out.dot(part.matrix_world @ Vector(c)) for c in part.bound_box]
    return (min(ends) + max(ends)) / 2, max(ends)


def armour(name, on, outlines, thickness=0.03, side="top", chamfer=0.1, sunk=0.02, through=False, material=None, parent=None):
    """Plates that follow the surface of the part `on` and stand out of it by `thickness`.

    `outlines` is one outline or a list of them, as (x, y) points from the top or bottom, (x, z) from the front or
    back, (y, z) from the left or right, in the world. `chamfer` cuts off their corners. They cover the half of the
    part that faces this side, or both halves with `through`.
    """
    if not hasattr(outlines[0][0], "__len__"):
        outlines = [outlines]
    middle, end = _reach(on, side)
    low = middle if not through else -end - 10 * abs(end - middle) - 1
    shell = _offset(on, thickness)
    try:
        bm = bmesh.new()
        for outline in outlines:
            piece = _tool(_sheet(outline, side, chamfer), side, low, end + thickness + 1)
            mesh = bpy.data.meshes.new("piece")
            piece.to_mesh(mesh)
            piece.free()
            bm.from_mesh(mesh)
            bpy.data.meshes.remove(mesh)
        made = _object(name, bm, material, (0, 0, 0), (0, 0, 0), None, False)
        _combine(made, shell, "INTERSECT")
    finally:
        remove(shell.name)
    # Hollowed from below, so that it doesn't fill what it lies on.
    core = _offset(on, -sunk)
    try:
        _combine(made, core, "DIFFERENCE")
    finally:
        remove(core.name)
    _own_material(made, material)
    _centre(made)
    return attach(made, parent or on)


def _own_material(part, given):
    """One material for all of a part that was cut out of another."""
    if isinstance(given, str):
        given = bpy.data.materials.get(given) or material(given)
    part.data.materials.clear()
    part.data.materials.append(given or material("Main"))
    part.data.polygons.foreach_set("material_index", [0] * len(part.data.polygons))


def _centre(part):
    """Puts the origin of a part in its middle."""
    points = [v.co for v in part.data.vertices]
    middle = Vector([(min(p[i] for p in points) + max(p[i] for p in points)) / 2 for i in range(3)])
    part.data.transform(Matrix.Translation(-middle))
    part.location = part.location + middle


def surface(on, place, side="top"):
    """Where a part is hit from a side, and where its surface faces there. `place` is two numbers, as in an outline."""
    from mathutils.bvhtree import BVHTree

    mesh = _baked(on)
    bm = bmesh.new()
    bm.from_mesh(mesh)
    tree = BVHTree.FromBMesh(bm)
    bm.free()
    bpy.data.meshes.remove(mesh)
    out = Vector(DIRECTIONS[side])
    a, b = _flat_axes(side)
    start = out * (_reach(on, side)[1] + 1)
    start[a], start[b] = place
    point, normal, *_ = tree.ray_cast(start, -out)
    if point is None:
        raise ValueError(f"{on.name} isn't at {tuple(place)} seen from the {side}")
    return point, normal


def place(part, on, at, side="top", sink=0.0, turn=0.0, parent=True):
    """Stands a part on the surface of another, with its Z pointing out of it: a lamp, a bolt, a turret. `turn` goes
    around that in degrees, and `sink` pushes it in."""
    point, normal = surface(on, at, side)
    forward = Vector((0, -1, 0)) if abs(normal.y) < 0.9 else Vector((0, 0, 1))
    across = forward.cross(normal).normalized() * -1
    frame = Matrix((across, normal.cross(across), normal)).transposed()
    low = min((v.co.z for v in part.data.vertices), default=0) if part.type == "MESH" else 0
    frame = frame @ Matrix.Rotation(math.radians(turn), 3, "Z")
    # Into the mesh, so that the part's own rotation stays 0.
    bpy.context.view_layer.update()
    part.data.transform(frame.to_4x4() @ Matrix.Translation((0, 0, -low - sink)))
    part.data.update()
    held, part.parent = part.parent, None
    part.matrix_world = Matrix.Translation(point)
    return attach(part, on) if parent else attach(part, held) if held else part


def letters(name, text, height, on=None, at=(0, 0), side="top", turn=0.0, thickness=0.004, font=None, spacing=1.0, align="CENTER", location=(0, 0, 0), material=None, parent=None):
    """Writing that lies on the surface of the part `on`, or stands by itself at `location`, seen from a `side`.

    `height` is that of a capital letter, `at` the middle of the line (or its start or end, with `align` "LEFT" or
    "RIGHT") as in an outline, and `turn` goes against the clock in degrees. `font` is a font file.
    """
    curve = bpy.data.curves.new(name, "FONT")
    curve.body, curve.size = text, height / 0.7
    curve.align_x, curve.align_y = align, "CENTER"
    curve.space_character = spacing
    if font:
        curve.font = bpy.data.fonts.load(font, check_existing=True)
    curve.extrude = thickness / 2
    curve.resolution_u = 4
    frame = _facing(side).to_4x4() @ Matrix.Rotation(math.radians(turn), 4, "Z")
    if on is not None:
        middle, end = _reach(on, side)
        curve.extrude = (end - middle) / 2 + 1
        centre = Vector(DIRECTIONS[side]) * (middle + curve.extrude)
        a, b = _flat_axes(side)
        centre[a], centre[b] = at
    holder = bpy.data.objects.new("letters", curve)
    bpy.context.scene.collection.objects.link(holder)
    holder.matrix_world = Matrix.Translation(centre if on is not None else location) @ frame
    mesh = _baked(holder)
    bpy.data.objects.remove(holder)
    bpy.data.curves.remove(curve)
    if not mesh.polygons:
        raise ValueError(f"the font has nothing for {text!r}")
    bm = bmesh.new()
    bm.from_mesh(mesh)
    bpy.data.meshes.remove(mesh)
    bmesh.ops.remove_doubles(bm, verts=bm.verts, dist=1e-6)
    made = _object(name, bm, material, (0, 0, 0), (0, 0, 0), None, False)
    if on is not None:
        for out, how in ((thickness, "INTERSECT"), (-thickness, "DIFFERENCE")):
            shell = _offset(on, out)
            try:
                _combine(made, shell, how)
            finally:
                remove(shell.name)
    _own_material(made, material)
    _centre(made)
    mark(made, lettering=True)
    above = parent or on
    return attach(made, above) if above is not None else made


def symmetric(part, axis="x"):
    """Makes the other half of a part: what it has on one side of the model's middle is mirrored to the other side,
    within the same part."""
    bpy.context.view_layer.update()
    flip = Matrix.Diagonal([-1 if a == axis else 1 for a in "xyz"] + [1])
    bm = bmesh.new()
    bm.from_mesh(part.data)
    both = part.matrix_world.inverted() @ flip @ part.matrix_world
    copy = bmesh.ops.duplicate(bm, geom=bm.verts[:] + bm.edges[:] + bm.faces[:])["geom"]
    bmesh.ops.transform(bm, matrix=both, verts=[g for g in copy if isinstance(g, bmesh.types.BMVert)])
    bmesh.ops.reverse_faces(bm, faces=[g for g in copy if isinstance(g, bmesh.types.BMFace)])
    bm.to_mesh(part.data)
    bm.free()
    part.data.update()
    return part


# Scenes


# Where a file is looked for that isn't given by its whole path.
ROOT = ""


def use(file, name=None, location=(0, 0, 0), rotation=(0, 0, 0), scale=1.0, parent=None):
    """Puts a copy of another model in this one, under an empty `name`, which is what to move, turn and scale. Its
    file isn't changed, and doesn't change this model later. Parts and materials get the name in front of theirs:
    `Merlin/Hull`. Cameras, lights and what is marked as a set stay out.
    """
    import os

    path = os.path.join(ROOT, file)
    if not path.endswith(".blend"):
        raise ValueError("use a .blend file; import others with bpy.ops.import_scene and the like")
    if not os.path.isfile(path):
        raise ValueError(f"there is no model {file}")
    name = name or os.path.splitext(os.path.basename(path))[0]
    if name in bpy.data.objects:
        raise ValueError(f"there is a part {name} already; take it out first with shapes.remove_all")
    before, libraries = set(bpy.data.materials), set(bpy.data.libraries)
    with bpy.data.libraries.load(path, link=False) as (there, here):
        here.scenes = there.scenes[:1]
        known = {*there.objects, *there.materials}
    for library in set(bpy.data.libraries) - libraries:
        bpy.data.libraries.remove(library)

    def named(thing):
        # Blender numbers a name that is taken here.
        plain = thing.name.rpartition(".")[0]
        thing.name = f"{name}/{plain if thing.name not in known and plain in known else thing.name}"

    scene = here.scenes[0]
    parts = [p for p in scene.objects if p.type not in {"CAMERA", "LIGHT"} and not p.get("set")]
    spare = [p for p in scene.objects if p not in parts]
    scene.view_layers[0].update()
    places = {p: p.matrix_world.copy() for p in parts}
    holder = bpy.data.objects.new(name, None)
    bpy.context.scene.collection.objects.link(holder)
    for p in parts:
        bpy.context.scene.collection.objects.link(p)
        named(p)
        if p.parent not in places:
            p.parent = holder
            p.matrix_parent_inverse = Matrix()
            p.matrix_world = places[p]
    for p in spare:
        bpy.data.objects.remove(p)
    bpy.data.scenes.remove(scene)
    for made in set(bpy.data.materials) - before:
        named(made)
    holder.empty_display_size = 0.1
    holder.matrix_world = Matrix.LocRotScale(location, _euler(rotation), Vector((scale, scale, scale)))
    bpy.context.view_layer.update()
    return attach(holder, parent) if parent is not None else holder


def remove_all(name):
    """Deletes a part and everything that hangs under it, such as a model that `use` put in."""
    for gone in [part(name), *part(name).children_recursive]:
        bpy.data.objects.remove(gone)


def _aimed(made, place, look, roll=0.0):
    way = Vector(look) - Vector(place)
    if way.length < 1e-6:
        raise ValueError("it can't look at the point where it is")
    turn = way.to_track_quat("-Z", "Y").to_matrix() @ Matrix.Rotation(math.radians(roll), 3, "Z")
    made.matrix_world = Matrix.Translation(place) @ turn.to_4x4()
    return made


def camera(place, look, lens=50.0, roll=0.0):
    """Sets the camera of the scene at `place`, looking at a point. Pictures use it when nobody says where from."""
    scene = bpy.context.scene
    made = bpy.data.objects.get("Camera")
    if made is None or made.type != "CAMERA":
        made = bpy.data.objects.new("Camera", bpy.data.cameras.new("Camera"))
        scene.collection.objects.link(made)
    made.data.lens = lens
    made.data.clip_start, made.data.clip_end = 0.01, 10000
    scene.camera = made
    return _aimed(made, place, look, roll)


def light(name, place, look=(0, 0, 0), kind="area", power=100.0, size=1.0, color="#ffffff"):
    """Adds a light, or changes the one of this name. `area` is a window or lamp of `size` meters, `spot` a beam of
    `size` degrees, `point` a bulb, all with a power in watts; `sun` comes from `place` to `look` everywhere and has
    a power of 1 to 5. Pictures use a scene's own lights when nobody says which."""
    kinds = {"area": "AREA", "spot": "SPOT", "point": "POINT", "sun": "SUN"}
    if kind not in kinds:
        raise ValueError(f"a light is {', '.join(kinds)}")
    old = bpy.data.objects.get(name)
    if old is not None:
        if old.type != "LIGHT":
            raise ValueError(f"{name} is a part already")
        bpy.data.objects.remove(old)
    data = bpy.data.lights.new(name, kinds[kind])
    data.energy, data.color = power, globals()["color"](color) if isinstance(color, str) else color
    if kind == "area":
        data.size = size
    elif kind == "spot":
        data.spot_size, data.spot_blend = math.radians(size), 0.4
    elif kind == "point":
        data.shadow_soft_size = size / 2
    else:
        data.angle = math.radians(1)
    made = bpy.data.objects.new(name, data)
    bpy.context.scene.collection.objects.link(made)
    return _aimed(made, place, look)


# Figures


# Of someone 1 tall who faces -Y: how high the hips are, how far the back leans, and where ankles and wrists are, the
# left ones first. Left is +X.
POSES = {
    "stand": (0.515, 0, ((0.055, 0.01, 0.05), (-0.06, -0.03, 0.05)), ((0.15, -0.03, 0.5), (-0.15, -0.04, 0.5))),
    "walk": (0.5, 4, ((0.045, -0.15, 0.05), (-0.045, 0.19, 0.085)), ((0.14, 0.1, 0.53), (-0.14, -0.15, 0.55))),
    "run": (0.49, 16, ((0.045, -0.2, 0.16), (-0.045, 0.3, 0.2)), ((0.12, 0.08, 0.66), (-0.1, -0.24, 0.76))),
    "sit": (0.285, -2, ((0.06, -0.24, 0.05), (-0.06, -0.25, 0.05)), ((0.07, -0.2, 0.345), (-0.07, -0.2, 0.345))),
    "crouch": (0.21, 24, ((0.08, -0.07, 0.05), (-0.07, 0.07, 0.075)), ((0.08, -0.24, 0.3), (-0.08, -0.24, 0.26))),
    "kneel": (0.3, 6, ((0.06, -0.2, 0.05), (-0.055, 0.2, 0.05)), ((0.07, -0.2, 0.36), (-0.13, -0.08, 0.34))),
    "hips": (0.515, 0, ((0.075, 0, 0.05), (-0.075, -0.02, 0.05)), ((0.125, -0.02, 0.57), (-0.125, -0.02, 0.57))),
    "crossed": (0.515, 0, ((0.055, 0.01, 0.05), (-0.065, -0.03, 0.05)), ((-0.035, -0.095, 0.71), (0.035, -0.115, 0.68))),
    "point": (0.515, 0, ((0.055, 0.02, 0.05), (-0.055, -0.03, 0.05)), ((0.15, -0.03, 0.5), (-0.13, -0.31, 0.84))),
}
HAIR = ("short", "long", "bun", "tail", "none")


def figure(name, height=1.75, pose="stand", location=(0, 0, 0), turn=0.0, lean=None, left_hand=None, right_hand=None, left_foot=None, right_foot=None, looks=None, build=1.0, hair="short", clothes=None, skin=None, hair_color=None, boots=None, parent=None):
    """A simple person for scenes, who stands on `location`, faces -Y and is turned by `turn` degrees: for figures
    that are small in a picture, seen from behind, or dark against the light. It has no face.

    `left_hand` and `right_hand` are points that the fingertips touch, `left_foot` and `right_foot` ones that a heel stands on
    and `looks` what the head turns to, all in the world. `lean` bends the back forward in degrees, and `build` makes
    someone slighter or broader. The colors are materials. Prints how far a hand or foot is from a point out of its reach.
    """
    if pose not in POSES:
        raise ValueError(f"a pose is {', '.join(POSES)}")
    if hair not in HAIR:
        raise ValueError(f"hair is {', '.join(HAIR)}")
    clothes = clothes or material("FigureClothes", "#4b5563", roughness=0.9)
    boots = boots or material("FigureBoots", "#2b2622", roughness=0.7)
    skin = skin or material("FigureSkin", "#b98a6c", roughness=0.6)
    hair_color = hair_color or material("FigureHair", "#3a2a1e", roughness=0.8)
    hips, usual, feet, hands = POSES[pose]
    lean = usual if lean is None else lean
    frame = Matrix.LocRotScale(location, _euler((0, 0, turn)), Vector((height, height, height)))
    inner = frame.inverted()
    here = lambda point: inner @ Vector(point)

    pelvis = Vector((0, 0, hips))
    bend = Matrix.Rotation(math.radians(lean), 3, "X")
    spine = lambda x, y, z: pelvis + bend @ Vector((x, y, z))
    fat = lambda r: r * build
    body, shoes, palms = [], [], []

    wanted = {"left foot": left_foot, "right foot": right_foot, "left hand": left_hand, "right hand": right_hand}
    for side, sign in (("left", 1), ("right", -1)):
        at = 0 if sign > 0 else 1
        goal = Vector(feet[at])
        if wanted[f"{side} foot"] is not None:
            goal = here(wanted[f"{side} foot"]) + Vector((0, 0, 0.05))
        hip = pelvis + Vector((0.046 * sign, 0, -0.01))
        knee, ankle = _bent(hip, goal, 0.235, 0.235, Vector((0.15 * sign, -1, 0)))
        _far(name, f"{side} foot", wanted, (ankle - goal).length * height)
        body += [(hip, fat(0.053), knee, fat(0.037)), (knee, fat(0.036), knee.lerp(ankle, 0.35), fat(0.036)), (knee.lerp(ankle, 0.35), fat(0.036), ankle, 0.025)]
        # The toes rest on the ground when the heel is up.
        way = Vector((0.14 * sign, -1, 0)).normalized()
        drop = min(max(ankle.z - 0.05, 0), 0.05)
        if knee.z < 0.09 and knee.y < ankle.y:
            way, drop = Vector((0, 0.25, -1)).normalized(), 0
        heel, toe = ankle + Vector((0, 0, -0.027)) - way * 0.012, ankle + way * 0.095 + Vector((0, 0, -0.032 - drop))
        shoes += [(ankle + (knee - ankle).normalized() * 0.07, 0.031, ankle, 0.029), (ankle, 0.029, heel, 0.023), (heel, 0.022, ankle.lerp(toe, 0.62) + Vector((0, 0, -0.006)), 0.024), (ankle, 0.027, ankle.lerp(toe, 0.62), 0.022), (ankle.lerp(toe, 0.62), 0.022, toe, 0.017)]

        shoulder = spine(0.098 * sign * (0.6 + 0.4 * build), 0, 0.3)
        target = wanted[f"{side} hand"]
        goal = Vector(hands[at])
        if target is not None:
            tip = here(target)
            goal = tip - (tip - shoulder).normalized() * 0.098
        elif lean != usual:
            goal = spine(*(Matrix.Rotation(math.radians(-usual), 3, "X") @ (goal - pelvis)))
        hint = Vector((0.5 * sign, 0.5, -0.9)) if pose not in {"hips"} or target is not None else Vector((1.0 * sign, 0.5, 0))
        elbow, wrist = _bent(shoulder, goal, 0.172, 0.15, hint)
        _far(name, f"{side} hand", wanted, (wrist - goal).length * height)
        body += [(shoulder, fat(0.034), elbow, fat(0.026)), (elbow, fat(0.026), wrist, 0.019)]
        along = (here(target) - wrist if target is not None else wrist - elbow).normalized()
        palms += _hand(wrist, along, sign, flat=target is not None or pose == "point")

    for z, wide, thick in ((0.02, 0.036, 0.064), (0.1, 0.03, 0.056), (0.19, 0.04, 0.063), (0.25, 0.046, 0.06)):
        body.append((spine(-wide * build, 0, z), fat(thick), spine(wide * build, 0, z), fat(thick)))
    for sign in (1, -1):
        body += [(spine(0.03 * sign, 0, 0.02), fat(0.06), spine(0.038 * sign, 0, 0.22), fat(0.06))]
    body += [(spine(-0.08 * build, 0, 0.3), fat(0.036), spine(0.08 * build, 0, 0.3), fat(0.036)), (spine(0, 0.005, 0.3), 0.045, spine(0, -0.002, 0.335), 0.034)]

    base = spine(0, -0.004, 0.335)
    top = base + Matrix.Rotation(math.radians(lean * 0.4), 3, "X") @ Vector((0, -0.012, 0.085))
    face = Vector((0, -1, 0))
    if looks is not None:
        face = (here(looks) - top).normalized()
        # A neck turns so far and no further.
        flat = max(-1.3, min(1.3, math.atan2(face.x, -face.y)))
        rise = max(-0.7, min(0.7, math.asin(max(-1, min(1, face.z)))))
        face = Vector((math.sin(flat) * math.cos(rise), -math.cos(flat) * math.cos(rise), math.sin(rise)))
    across = (-face).cross(Vector((0, 0, 1))).normalized()
    skull = Matrix((across, -face, across.cross(-face))).transposed()
    on_head = lambda x, y, z: top + skull @ Vector((x, y, z))
    ball = lambda x, y, z, r: (on_head(x, y, z), r, on_head(x, y, z), r)
    head = [(base + Vector((0, 0.004, -0.03)), 0.03, top + Vector((0, 0.006, -0.02)), 0.028)]
    head += [(on_head(0, 0.012, 0.022), 0.056, on_head(0, -0.012, 0.018), 0.052), (on_head(0, -0.016, 0.0), 0.046, on_head(0, -0.034, -0.042), 0.022)]
    head += [(on_head(0, -0.066, 0.006), 0.006, on_head(0, -0.074, -0.012), 0.008), ball(0.054, 0.006, -0.004, 0.011), ball(-0.054, 0.006, -0.004, 0.011)]
    strands = []
    if hair != "none":
        strands += [(on_head(0, 0.022, 0.03), 0.06, on_head(0, -0.004, 0.044), 0.05), (on_head(0, 0.03, 0.02), 0.055, on_head(0, 0.03, -0.012), 0.046)]
    if hair == "long":
        for x in (-0.03, 0, 0.03):
            strands.append((on_head(x, 0.03, 0.0), 0.036, spine(x * 1.3, 0.05, 0.25), 0.026))
    elif hair == "bun":
        strands.append(ball(0, 0.085, 0.05, 0.028))
    elif hair == "tail":
        strands += [(on_head(0, 0.07, 0.045), 0.02, on_head(0, 0.11, 0.02), 0.022), (on_head(0, 0.11, 0.02), 0.022, on_head(0, 0.105, -0.08), 0.008)]

    grown = lambda pieces: [(frame @ a, ra * height, frame @ b, rb * height) for a, ra, b, rb in pieces]
    made = _grown(name, grown(body), height * 0.008, clothes)
    for what, pieces, grain, look in (("Boots", shoes, 0.0055, boots), ("Hands", palms, 0.0026, skin), ("Head", head, 0.0042, skin), ("Hair", strands, 0.0055, hair_color)):
        if pieces:
            attach(_grown(name + what, grown(pieces), height * grain, look), made)
    if left_foot is None and right_foot is None:
        # Smoothing makes the soles a little thinner.
        bpy.context.view_layer.update()
        low = min((p.matrix_world @ Vector(c)).z for p in [made, *made.children] for c in p.bound_box)
        made.location.z += frame.translation.z - low
    return attach(made, parent) if parent is not None else made


def _far(name, what, wanted, distance):
    if wanted[what] is not None and distance > 0.02:
        print(f"the {what} of {name} is {distance:.2f} m short of its point; move {name} closer, or lean")


def _bent(start, goal, first, second, hint):
    """The joint and the end of a limb of two lengths that goes from `start` to `goal` and bends toward `hint`."""
    way = goal - start
    far = max(min(way.length, (first + second) * 0.999), abs(first - second) + 1e-4)
    way = way.normalized() if way.length > 1e-6 else Vector((0, 0, -1))
    along = (first**2 - second**2 + far**2) / (2 * far)
    out = hint - way * hint.dot(way)
    if out.length < 1e-4:
        out = way.orthogonal()
    joint = start + way * along + out.normalized() * math.sqrt(max(first**2 - along**2, 0))
    return joint, start + way * far


def _hand(wrist, along, sign, flat):
    """A hand of someone 1 tall, with its fingers straight or relaxed."""
    down = Vector((0, 0, -1))
    # The thumb is on top of a hand that reaches, and in front of one that hangs.
    up = -down - along * (-down).dot(along)
    up = up.normalized() if up.length > 0.3 else Vector((0, -1, 0))
    inward = along.cross(up) * sign
    at = lambda a, u, i: wrist + along * a + up * u + inward * i
    bones = [(at(0, 0, 0), 0.016, at(0.022, 0.008, 0), 0.013), (at(0.01, 0, 0), 0.014, at(0.045, 0.014, 0), 0.0105), (at(0.01, 0, 0), 0.014, at(0.043, -0.012, 0), 0.0095)]
    for finger, (u, reach) in enumerate(((0.0165, 0.092), (0.006, 0.098), (-0.0045, 0.093), (-0.0145, 0.082))):
        curl = 0.0 if flat else 0.014 + finger * 0.003
        middle = at(0.045 + (reach - 0.045) * 0.5, u * 1.08, curl * 0.35)
        bones += [(at(0.042, u, 0), 0.0066, middle, 0.006), (middle, 0.006, at(reach - curl * 0.5, u * 1.1, curl), 0.0048)]
    bones += [(at(0.012, 0.012, 0.004), 0.0085, at(0.034, 0.033, 0.01), 0.007), (at(0.034, 0.033, 0.01), 0.007, at(0.055, 0.037, 0.012), 0.0055)]
    return bones


def _grown(name, pieces, grain, material):
    """One smooth skin around `pieces`, each from a point with a radius to another."""
    bm = bmesh.new()
    for a, ra, b, rb in pieces:
        for at, r in ((a, ra), (b, rb)):
            bmesh.ops.create_uvsphere(bm, u_segments=16, v_segments=10, radius=r, matrix=Matrix.Translation(at))
        way = b - a
        if way.length > 1e-6:
            # Where a cone touches both balls.
            slope = max(-0.95, min(0.95, (ra - rb) / way.length))
            shrink = math.sqrt(1 - slope * slope)
            unit = way.normalized()
            low, high = a + unit * ra * slope, b + unit * rb * slope
            turn = unit.to_track_quat("Z", "Y").to_matrix().to_4x4()
            place = Matrix.Translation((low + high) / 2) @ turn
            bmesh.ops.create_cone(bm, cap_ends=True, segments=16, radius1=ra * shrink, radius2=rb * shrink, depth=(high - low).length, matrix=place)
    made = _object(name, bm, material, (0, 0, 0), (0, 0, 0), None, True)
    skin = made.modifiers.new("skin", "REMESH")
    skin.mode, skin.voxel_size, skin.use_smooth_shade = "VOXEL", grain, True
    soft = made.modifiers.new("soft", "SMOOTH")
    soft.factor, soft.iterations = 0.5, 6
    mesh = _baked(made)
    old, made.data = made.data, mesh
    made.modifiers.clear()
    bpy.data.meshes.remove(old)
    mesh.name = name
    _own_material(made, material)
    mesh.polygons.foreach_set("use_smooth", [True] * len(mesh.polygons))
    _centre(made)
    return made
