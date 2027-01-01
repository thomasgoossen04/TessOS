"""Renders a still of the open model, and the data that the drawing styles need."""

import math
import os

import bpy
import numpy as np
from mathutils import Matrix, Vector

OWN = "Still "
# The pixels around a tight picture, where no line is found.
EDGE = 8
SIDES = {
    "corner": (-35, 20),
    "front": (0, 0),
    "back": (180, 0),
    "left": (90, 0),
    "right": (-90, 0),
    "top": (0, 90),
    "bottom": (0, -90),
}


def solid(part):
    return part.type in {"MESH", "CURVE", "SURFACE", "FONT", "META"} and not part.hide_render


def clear(part):
    """Whether it is glass, which a drawing looks through."""
    made = [slot.material for slot in part.material_slots if slot.material]
    if not made:
        return False
    for material in made:
        node = next((n for n in material.node_tree.nodes if n.type == "BSDF_PRINCIPLED"), None) if material.node_tree else None
        if node is None:
            if not any(n.type == "BSDF_TRANSPARENT" for n in (material.node_tree.nodes if material.node_tree else [])):
                return False
        elif node.inputs["Alpha"].default_value > 0.6 and node.inputs["Transmission Weight"].default_value < 0.5:
            return False
    return True


def glowing(part):
    """Whether all of it gives off light."""
    made = [slot.material for slot in part.material_slots if slot.material and slot.material.node_tree]
    nodes = [next((n for n in m.node_tree.nodes if n.type == "BSDF_PRINCIPLED"), None) for m in made]
    return bool(nodes) and all(n and n.inputs["Emission Strength"].default_value > 0 for n in nodes)


def points(parts):
    """The corners of the parts as they are, in the world."""
    graph = bpy.context.evaluated_depsgraph_get()
    rows = []
    for part in parts:
        shown = part.evaluated_get(graph)
        mesh = shown.to_mesh()
        if mesh and mesh.vertices:
            at = np.empty(len(mesh.vertices) * 3, "f4")
            mesh.vertices.foreach_get("co", at)
            turn = np.array(part.matrix_world, "f8")
            rows.append(at.reshape(-1, 3) @ turn[:3, :3].T + turn[:3, 3])
        shown.to_mesh_clear()
    if not rows:
        raise ValueError("there is nothing to show")
    return np.concatenate(rows)


def own(name, data):
    made = bpy.data.objects.new(OWN + name, data)
    bpy.context.scene.collection.objects.link(made)
    return made


def add_camera(job, at):
    """A camera that sees all of the points `at`, from a side or from `azimuth height` in degrees."""
    scene = bpy.context.scene
    where = (job["from"] or "").strip()
    if where == "camera" or (not where and scene.camera and not scene.camera.name.startswith(OWN)):
        if scene.camera is None:
            raise ValueError("the model has no camera; add one with shapes.camera, or say where to look from")
        return scene.camera
    if where in SIDES or not where:
        azimuth, height = SIDES[where or "corner"]
    else:
        try:
            azimuth, height = (float(v) for v in where.replace(",", " ").split())
        except ValueError:
            raise ValueError("look from front, back, left, right, top, bottom, corner, camera, or two numbers: degrees around it and degrees up") from None
    data = bpy.data.cameras.new(OWN + "camera")
    data.sensor_width, data.lens = 36, job["lens"]
    data.sensor_fit = "HORIZONTAL"
    around, up = math.radians(azimuth), math.radians(max(-90, min(90, height)))
    turn = Matrix.Rotation(around, 3, "Z") @ Matrix.Rotation(math.pi / 2 - up, 3, "X") @ Matrix.Rotation(math.radians(job["roll"]), 3, "Z")
    # The nearest place where every point is inside the four sides of the view.
    seen = at @ np.array(turn)
    if job["flat"]:
        return add_flat_camera(job, data, turn, seen)
    room = 0.9 * max(job["zoom"], 0.05)
    wide = 18 / data.lens * room
    tall = wide * job["height"] / job["width"]
    right, left = (seen[:, 0] + wide * seen[:, 2]).max(), (wide * seen[:, 2] - seen[:, 0]).max()
    over, under = (seen[:, 1] + tall * seen[:, 2]).max(), (tall * seen[:, 2] - seen[:, 1]).max()
    away = max((right + left) / (2 * wide), (over + under) / (2 * tall), seen[:, 2].max() + 1e-3)
    place = turn @ Vector(((right - left) / 2, (over - under) / 2, away))
    size = float((at.max(0) - at.min(0)).max())
    data.clip_start, data.clip_end = max(size * 1e-3, 1e-4), max(away * 20, size * 50)
    made = own("camera", data)
    made.matrix_world = Matrix.Translation(place) @ turn.to_4x4()
    scene.camera = made
    return made


def add_flat_camera(job, data, turn, seen):
    """One without perspective. A tight picture gets the size that the model has in it."""
    low, high = seen.min(0), seen.max(0)
    size = np.maximum(high - low, 1e-6)
    if job["tight"]:
        finest = max(size[0] / (job["width"] - 2 * EDGE), size[1] / (job["height"] - 2 * EDGE))
        job["width"], job["height"] = (max(16, math.ceil(size[i] / finest) + 2 * EDGE) for i in (0, 1))
        render_ = bpy.context.scene.render
        render_.resolution_x, render_.resolution_y = job["width"], job["height"]
    else:
        finest = max(size[0] / job["width"], size[1] / job["height"]) / 0.9 / max(job["zoom"], 0.05)
    data.type = "ORTHO"
    data.ortho_scale = finest * job["width"]
    away = float(size.max())
    data.clip_start, data.clip_end = away + float(size[2]) * job["cut"] - away * 1e-3, away * 50
    made = own("camera", data)
    place = turn @ Vector(((low[0] + high[0]) / 2, (low[1] + high[1]) / 2, high[2] + away))
    made.matrix_world = Matrix.Translation(place) @ turn.to_4x4()
    bpy.context.scene.camera = made
    return made


def add_light(name, place, aim, size, power, rgb=(1, 1, 1)):
    data = bpy.data.lights.new(OWN + name, "AREA")
    data.shape = "RECTANGLE"
    data.size, data.size_y = size
    data.energy, data.color = power, rgb
    made = own(name, data)
    made.location = place
    made.rotation_euler = (Vector(aim) - Vector(place)).to_track_quat("-Z", "Y").to_euler()


def add_sun(rgb, power, azimuth, height, soft):
    data = bpy.data.lights.new(OWN + "sun", "SUN")
    data.energy, data.color, data.angle = power, rgb, math.radians(soft)
    made = own("sun", data)
    up = math.radians(height)
    made.rotation_euler = Vector((math.cos(azimuth) * math.cos(up), math.sin(azimuth) * math.cos(up), math.sin(up))).to_track_quat("Z", "Y").to_euler()


def add_world(rgb, strength):
    world = bpy.data.worlds.new(OWN + "world")
    if world.node_tree is None:
        world.use_nodes = True
    node = next(n for n in world.node_tree.nodes if n.type == "BACKGROUND")
    node.inputs[0].default_value, node.inputs[1].default_value = (*rgb, 1), strength
    bpy.context.scene.world = world


def add_lights(kind, camera, at):
    """Lights around the points `at`, placed by where the camera is."""
    if not kind:
        kind = "own" if any(o.type == "LIGHT" for o in bpy.context.scene.objects) else "studio"
    if kind == "own":
        if bpy.context.scene.world is None:
            add_world((0.5, 0.53, 0.58), 0.35)
        return
    for light in [o for o in bpy.context.scene.objects if o.type == "LIGHT"]:
        light.hide_render = True
    low, high = at.min(0), at.max(0)
    middle = Vector((low + high) / 2)
    reach = max(float(np.linalg.norm(high - low)) / 2, 1e-3)
    back = camera.matrix_world.to_3x3().col[2]
    near = Vector((back.x, back.y, 0))
    near = near.normalized() if near.length > 0.05 else Vector((0, -1, 0))
    side = Vector((-near.y, near.x, 0))

    def area(name, toward, right, up, size, power, rgb=(1, 1, 1), aim=(0, 0, 0)):
        spot = lambda v: middle + (near * v[0] + side * v[1] + Vector((0, 0, v[2]))) * reach
        add_light(name, spot((toward, right, up)), spot(aim), [s * reach for s in size], power * reach * reach, rgb)

    angle = math.atan2(near.y, near.x)
    if kind == "studio":
        area("strip", -0.03, -0.35, 1.1, (0.1, 2.2), 11)
        area("edge", 0.5, 0.7, 0.9, (2.2, 0.1), 15)
        area("front", 1.0, -1.0, 0.4, (0.5, 0.5), 4.2)
        area("behind", -1.45, 0.25, 0.7, (0.9, 0.2), 16)
        area("below", 1.1, 0.4, -0.5, (1.0, 0.3), 1.3)
        add_world((0.5, 0.53, 0.58), 0.35)
    elif kind == "day":
        add_sun((1.0, 0.95, 0.87), 3.5, angle - 0.9, 48, 1)
        add_world((0.55, 0.68, 0.9), 0.7)
    elif kind == "evening":
        add_sun((1.0, 0.62, 0.34), 3.2, angle + 1.9, 12, 1.5)
        add_world((0.34, 0.4, 0.62), 0.45)
    elif kind == "lamp":
        area("lamp", 0.55, -0.9, 1.2, (0.25, 0.25), 16, (1.0, 0.86, 0.7))
        add_world((0.3, 0.4, 0.6), 0.06)
    elif kind == "moon":
        add_sun((0.62, 0.75, 1.0), 1.5, angle + 2.3, 38, 0.6)
        add_world((0.2, 0.28, 0.45), 0.16)
    else:
        raise ValueError("the lights are studio, day, evening, lamp, moon or own")


def use_best_device(scene):
    """Graphics cards when Blender can, or the processor. Gives the name of what it uses."""
    try:
        cycles = bpy.context.preferences.addons["cycles"].preferences
    except KeyError:
        return "the processor"
    for kind in ("OPTIX", "CUDA", "HIP", "ONEAPI", "METAL"):
        try:
            cycles.compute_device_type = kind
            found = [d for d in cycles.get_devices_for_type(kind) if d.type == kind]
        except Exception:
            continue
        if found:
            for device in cycles.devices:
                device.use = device.type == kind
            scene.cycles.device = "GPU"
            return found[0].name
    cycles.compute_device_type = "NONE"
    scene.cycles.device = "CPU"
    return "the processor"


def render(path, kind="PNG"):
    """Renders to `path`, on the processor when the graphics card fails."""
    scene = bpy.context.scene
    scene.render.filepath = path
    image = scene.render.image_settings
    image.file_format = kind
    image.color_mode = "RGBA"
    image.color_depth = "32" if kind == "OPEN_EXR" else "8"
    try:
        bpy.ops.render.render(write_still=True)
    except RuntimeError:
        if scene.cycles.device != "GPU":
            raise
        scene.cycles.device = "CPU"
        bpy.ops.render.render(write_still=True)
    if not os.path.exists(path):
        raise RuntimeError("Blender rendered nothing")


def data_material(kind):
    """Gives off what a drawing has to know about each point instead of light."""
    material = bpy.data.materials.new(OWN + kind)
    if material.node_tree is None:
        material.use_nodes = True
    nodes, links = material.node_tree.nodes, material.node_tree.links
    nodes.clear()
    out, glow = nodes.new("ShaderNodeOutputMaterial"), nodes.new("ShaderNodeEmission")
    links.new(glow.outputs[0], out.inputs[0])
    about = nodes.new("ShaderNodeNewGeometry")
    if kind != "ids":
        links.new(about.outputs[kind], glow.inputs[0])
        return material
    both, part = nodes.new("ShaderNodeCombineXYZ"), nodes.new("ShaderNodeObjectInfo")
    links.new(about.outputs["Random Per Island"], both.inputs[0])
    links.new(part.outputs["Object Index"], both.inputs[1])
    links.new(both.outputs[0], glow.inputs[0])
    return material


def read(path):
    image = bpy.data.images.load(path)
    wide, high = image.size
    pixels = np.empty(wide * high * 4, "f4")
    image.pixels.foreach_get(pixels)
    bpy.data.images.remove(image)
    os.remove(path)
    return pixels.reshape(high, wide, 4)[::-1]


def passes(folder, camera, step, solid_glass):
    """Writes the direction of each point's surface, its distance and the part it is on. Gives the number of
    the part at each pixel, and the parts in the order of their numbers from 1."""
    scene, layer = bpy.context.scene, bpy.context.view_layer
    cycles = scene.cycles
    cycles.samples, cycles.use_denoising, cycles.use_adaptive_sampling = 1, False, False
    cycles.pixel_filter_type, cycles.filter_width = "BOX", 0.01
    numbered = []
    for part in scene.objects:
        if solid(part) and (clear(part) and not solid_glass or part.is_shadow_catcher):
            part.hide_render = True
        elif solid(part):
            numbered.append(part)
            part.pass_index = len(numbered) * 4 + bool(part.get("lettering")) + 2 * glowing(part)
    found = {}
    for kind in ("Normal", "Position", "ids"):
        step(f"reading the shape, {len(found) + 1} of 3")
        layer.material_override = data_material(kind)
        path = os.path.join(folder, kind + ".exr")
        render(path, "OPEN_EXR")
        found[kind] = read(path)
    layer.material_override = None
    turn = np.array(camera.matrix_world.normalized(), "f4")
    normal = found["Normal"][..., :3]
    there = np.abs(normal).sum(-1) > 0.1
    depth = np.where(there, -((found["Position"][..., :3] - turn[:3, 3]) @ turn[:3, 2]), 0)
    # Above the two lowest bits, which say whether it is lettering or glows, each island of each part has a number.
    island = (found["ids"][..., 0] * 65521).astype("u4") & 0xFFFF
    part = np.round(found["ids"][..., 1]).astype("u4")
    number = (part >> 2).astype("u8") * 40503 + island.astype("u8") * 2654435 + 1
    ids = np.where(there, (number & 0x3FFFFFFF) << 2 | (part & 3), 0)
    normal.astype("<f4").tofile(os.path.join(folder, "normal"))
    depth.astype("<f4").tofile(os.path.join(folder, "depth"))
    ids.astype("<u4").tofile(os.path.join(folder, "ids"))
    return np.where(there, part >> 2, 0), numbered


def projected(seen, camera, job):
    """Where points in front of the camera are in the picture, in pixels."""
    if camera.data.type == "ORTHO":
        flat = seen[:, :2] / finest(camera, job)
    else:
        flat = seen[:, :2] / np.minimum(seen[:, 2:], -1e-6) * -job["width"] * focal(camera)
    return flat * (1, -1) + (job["width"] / 2, job["height"] / 2)


def finest(camera, job):
    """What a pixel of a flat picture measures."""
    fits = camera.data.sensor_fit
    wide = fits == "HORIZONTAL" or fits == "AUTO" and job["width"] >= job["height"]
    return camera.data.ortho_scale / (job["width"] if wide else job["height"])


def inner(here, flat, own, width):
    """The pixels that aren't near the edge of what shows of a part, or all of them when it is thin."""
    for far in (width // 50, width // 100, width // 200, width // 400):
        around = [np.clip(here + step, 0, len(flat) - 1) for step in (far, -far, far * width, -far * width)]
        inside = np.logical_and.reduce([own[flat[at]] for at in around])
        if inside.any():
            return here[inside]
    return here


def places(grid, numbered, aim, camera, job):
    """For each part, and for what hangs under it: the box around it, and a place in the middle of what shows."""
    view = np.array(camera.matrix_world.normalized().inverted())
    boxes, shows = {}, {}

    def add(name, low, high):
        if name in boxes:
            low, high = np.minimum(low, boxes[name][0]), np.maximum(high, boxes[name][1])
        boxes[name] = (low, high)

    flat = grid.ravel()
    order = np.argsort(flat, kind="stable")
    starts = np.searchsorted(flat[order], np.arange(len(numbered) + 2))
    for number, part in enumerate(numbered, 1):
        try:
            at = points([part]) @ view[:3, :3].T + view[:3, 3]
        except ValueError:
            continue
        at = projected(at, camera, job)
        names = [part.name, *(p.name for p in above(part))]
        here = order[starts[number]:starts[number + 1]]
        for name in names:
            add(name, at.min(0), at.max(0))
            if len(here):
                shows.setdefault(name, []).append(number)
    at = aim @ view[:3, :3].T + view[:3, 3]
    at = projected(at, camera, job)
    add("", at.min(0), at.max(0))
    found = {}
    for name, (low, high) in boxes.items():
        found[name] = {"box": [round(float(v), 2) for v in (*low, *high)]}
        if name in shows:
            here = np.concatenate([order[starts[n]:starts[n + 1]] for n in shows[name]])
            here = inner(here[::len(here) // 200000 + 1], flat, np.isin(np.arange(len(numbered) + 1), shows[name]), job["width"])
            x, y = here % job["width"], here // job["width"]
            nearest = np.argmin((x - x.mean()) ** 2 + (y - y.mean()) ** 2)
            found[name]["spot"] = [int(x[nearest]), int(y[nearest])]
    return found


def guides(at, camera, job):
    """The lines somebody would construct the drawing on, in pixels: axes and cross sections."""
    flat = at[:, :2] - at[:, :2].mean(0)
    _, axes = np.linalg.eigh(np.cov(flat.T) + np.eye(2) * 1e-9)
    along = np.array([axes[0, 1], axes[1, 1], 0.0])
    size = at.max(0) - at.min(0)
    spread = [np.ptp(flat @ axes[:, i]) for i in (1, 0)]
    if size[2] > 1.3 * spread[0]:
        along = np.array([0.0, 0.0, 1.0])
    other = np.array([-along[1], along[0], 0.0]) if along[2] == 0 else np.array([1.0, 0.0, 0.0])
    third = np.cross(along, other)
    frame = np.stack([along, other, third])
    inside = at @ frame.T
    low, high = inside.min(0), inside.max(0)
    middle, half = (low + high) / 2, (high - low) / 2
    body = np.median(inside, 0)
    lines = []
    for copy in (0.0, 0.012):
        shift = half[0] * copy
        lines.append([(low[0] - half[0] * 0.25, body[1], body[2] + shift), (high[0] + half[0] * 0.3, body[1], body[2] + shift)])
        wide = low[0] + half[0] * 2 * 0.3
        lines.append([(wide, low[1] - half[1] * 0.18, body[2] + shift), (wide, high[1] + half[1] * 0.18, body[2] + shift)])
        for share in (0.12, 0.3, 0.88):
            x = low[0] + (high[0] - low[0]) * share
            near = inside[np.abs(inside[:, 0] - x) < half[0] * 0.12]
            if len(near) < 8:
                continue
            centre = np.median(near, 0)
            spread = np.percentile(np.abs(near - centre), 60, axis=0) * 1.15 + half.max() * 0.02 + shift
            turns = np.linspace(0.3 * (copy > 0), 2 * math.pi + 0.5, 50)
            lines.append([(x, centre[1] + spread[1] * math.cos(t), centre[2] + spread[2] * math.sin(t)) for t in turns])
    view = np.array(camera.matrix_world.normalized().inverted())
    drawn = []
    for line in lines:
        seen = np.array(line) @ frame @ view[:3, :3].T + view[:3, 3]
        if (seen[:, 2] < -1e-3).all():
            drawn.append([[round(v, 1) for v in point] for point in projected(seen, camera, job).tolist()])
    return drawn, [[round(float(v), 4) for v in row] for row in np.stack([along, other])]


def focal(camera):
    """The width of the picture goes into the distance to it this often."""
    data, render_ = camera.data, bpy.context.scene.render
    fits = data.sensor_fit
    if fits == "AUTO":
        fits = "HORIZONTAL" if render_.resolution_x >= render_.resolution_y else "VERTICAL"
    if fits == "HORIZONTAL":
        return data.lens / data.sensor_width
    sensor = data.sensor_height if data.sensor_fit == "VERTICAL" else data.sensor_width
    return data.lens / sensor * render_.resolution_y / render_.resolution_x


def work(job, report, step):
    """Sets up the camera and the lights, renders, and tells what the drawing needs."""
    step("setting up the camera and the lights")
    scene = bpy.context.scene
    folder = job["folder"]
    for old in [o for o in bpy.data.objects if o.name.startswith(OWN)]:
        bpy.data.objects.remove(old)
    for part in scene.objects:
        if not part.visible_get():
            part.hide_render = True
    bpy.context.view_layer.update()
    shown = [part for part in scene.objects if solid(part)]
    model = [part for part in shown if not part.get("set")] or shown
    if job["part"]:
        aim = [part for part in shown if part.name == job["part"] or job["part"] in {p.name for p in above(part)}]
        if not aim:
            raise ValueError(f"there is no part {job['part']} that shows")
    else:
        aim = model
    scene.render.resolution_x, scene.render.resolution_y = job["width"], job["height"]
    scene.render.resolution_percentage = 100
    scene.render.pixel_aspect_x = scene.render.pixel_aspect_y = 1
    at = points(aim)
    camera = add_camera(job, at)
    if camera.data.type not in {"PERSP", "ORTHO"}:
        raise ValueError("the camera can't be a panoramic one")
    for part in shown:
        if job["hide"] and {part.name, *(p.name for p in above(part))} & set(job["hide"]):
            part.hide_render = True
    bpy.context.view_layer.update()
    add_lights(job["lights"], camera, at)
    if job["ground"]:
        low, high = at.min(0), at.max(0)
        reach = float((high - low).max()) * 4
        mesh = bpy.data.meshes.new(OWN + "ground")
        x, y, z = (low + high)[0] / 2, (low + high)[1] / 2, low[2] - 1e-4
        mesh.from_pydata([(x - reach, y - reach, z), (x + reach, y - reach, z), (x + reach, y + reach, z), (x - reach, y + reach, z)], [], [(0, 1, 2, 3)])
        own("ground", mesh).is_shadow_catcher = True
    if job.get("source"):
        # What the picture was made from, with everything it uses inside it.
        try:
            bpy.ops.file.pack_all()
        except RuntimeError:
            pass
        bpy.context.preferences.filepaths.save_version = 0
        bpy.ops.wm.save_as_mainfile(filepath=job["source"], compress=True, copy=True)

    scene.render.engine = "CYCLES"
    cycles = scene.cycles
    report["device"] = use_best_device(scene)
    cycles.samples, cycles.seed = job["samples"], job["seed"] & 0x7FFFFFFF
    cycles.use_adaptive_sampling, cycles.use_denoising = True, True
    scene.render.film_transparent = True
    scene.render.use_compositing = scene.render.use_sequencer = False
    for other in list(bpy.context.view_layer.layer_collection.children):
        other.indirect_only = False
    bpy.app.handlers.render_stats.append(lambda stats, *rest: "Sample " in str(stats) and step(f"rendering: {stats}"))
    report["size"] = [job["width"], job["height"]]
    if job["light"]:
        step("rendering")
        render(os.path.join(folder, "beauty.png"))
        lit = bpy.data.images.load(os.path.join(folder, "beauty.png"))
        pixels = np.empty(job["width"] * job["height"] * 4, "f4")
        lit.pixels.foreach_get(pixels)
        bpy.data.images.remove(lit)
        (pixels.reshape(job["height"], job["width"], 4)[::-1] * 255 + 0.5).astype("u1").tofile(os.path.join(folder, "beauty"))
    if job["passes"]:
        grid, numbered = passes(folder, camera, step, not job["light"])
        if job["places"]:
            report["places"] = places(grid, numbered, at, camera, job)
        report["guides"], report["axes"] = guides(points(model), camera, job)
        turn = camera.matrix_world.normalized()
        report["camera"] = [[round(v, 6) for v in turn.to_3x3().col[i]] for i in range(3)]
        if camera.data.type == "ORTHO":
            report["finest"] = finest(camera, job)
        else:
            report["focal"] = focal(camera)


def above(part):
    while part.parent:
        part = part.parent
        yield part
