"""Runs in Blender without a window: does one job on a model and writes a report of it as JSON."""

import contextlib
import hashlib
import io
import json
import os
import re
import sys
import traceback
import types

import bmesh
import bpy
from mathutils import Vector

job = json.load(open(sys.argv[sys.argv.index("--") + 1], encoding="utf-8"))
report = {"output": "", "error": ""}
SHAPES = {"MESH", "CURVE", "SURFACE", "FONT", "META"}
UNNAMED = re.compile(r"^(Cube|Sphere|Cylinder|Cone|Plane|Torus|Icosphere|Circle|Mesh|Object)(\.\d+)?$")


def principled(material):
    nodes = material.node_tree.nodes if material.node_tree else []
    return next((n for n in nodes if n.type == "BSDF_PRINCIPLED"), None)


def show_metal():
    """Metal can be set for Blender's solid view alone, which exports leave out."""
    for material in bpy.data.materials:
        node = principled(material)
        if node is None or material.metallic <= 0:
            continue
        metallic, roughness = node.inputs["Metallic"], node.inputs["Roughness"]
        if not metallic.is_linked and metallic.default_value == 0:
            metallic.default_value = material.metallic
            if not roughness.is_linked:
                roughness.default_value = material.roughness


def looks(material):
    node = principled(material)
    if node is None:
        return {"color": list(material.diffuse_color)[:3], "metallic": material.metallic, "roughness": material.roughness}
    value = lambda name: node.inputs[name].default_value
    return {
        "color": list(value("Base Color"))[:3],
        "metallic": value("Metallic") or material.metallic,
        "roughness": value("Roughness") if value("Metallic") or not material.metallic else material.roughness,
        "alpha": value("Alpha"),
        "glow": value("Emission Strength"),
    }


def rounded(values):
    return [round(v, 4) + 0.0 for v in values]


def describe():
    """The parts, what is wrong with them, and the materials."""
    bpy.context.view_layer.update()
    graph = bpy.context.evaluated_depsgraph_get()
    parts, problems, materials = {}, [], {}
    for part in bpy.context.scene.objects:
        if part.type in {"CAMERA", "LIGHT"}:
            continue
        about = {
            "parent": part.parent.name if part.parent else "",
            "place": rounded(v for row in part.matrix_world for v in row),
            "hidden": not part.visible_get(),
            "triangles": 0,
            "materials": [],
        }
        parts[part.name] = about
        if part.type not in SHAPES:
            continue
        shown = part.evaluated_get(graph)
        about["floats"] = bool(above(part, "floats"))
        mesh = shown.to_mesh()
        if mesh is None or not mesh.polygons:
            shown.to_mesh_clear()
            problems.append(f"{part.name} has no faces")
            continue
        points = [part.matrix_world @ v.co for v in mesh.vertices]
        about["low"] = rounded(min(p[i] for p in points) for i in range(3))
        about["high"] = rounded(max(p[i] for p in points) for i in range(3))
        about["triangles"] = sum(len(p.vertices) - 2 for p in mesh.polygons)
        # Sorted, so that a part that is built again in the same shape is the same.
        shape = json.dumps([sorted(rounded(v.co) for v in mesh.vertices), len(mesh.polygons)])
        about["shape"] = hashlib.md5(shape.encode()).hexdigest()
        for slot in part.material_slots:
            if slot.material:
                about["materials"].append(slot.material.name)
                materials[slot.material.name] = looks(slot.material)
        if not about["materials"]:
            problems.append(f"{part.name} has no material")
        problems += faults(part, mesh)
        shown.to_mesh_clear()
    problems += loose_parts({n: p for n, p in parts.items() if "low" in p and not p["hidden"]})
    return {"parts": parts, "materials": materials}, problems


def above(part, mark):
    """Whether a part or one that it hangs under has this mark."""
    while part is not None:
        if part.get(mark):
            return True
        part = part.parent
    return False


def faults(part, mesh):
    found = []
    if UNNAMED.match(part.name):
        found.append(f"{part.name} needs a name that says what it is")
    if any(abs(s - 1) > 1e-4 for s in part.scale):
        found.append(f"{part.name} has a scale that isn't applied to its mesh")
    bm = bmesh.new()
    bm.from_mesh(mesh)
    loose = sum(not v.link_faces for v in bm.verts)
    crowded = sum(len(e.link_faces) > 2 for e in bm.edges)
    open_edges = sum(len(e.link_faces) == 1 for e in bm.edges)
    flat = sum(f.calc_area() < 1e-12 for f in bm.faces)
    inside_out = not crowded and not open_edges and bm.calc_volume(signed=True) < 0
    bm.free()
    if loose:
        found.append(f"{part.name} has {loose} points without a face")
    if crowded:
        found.append(f"{part.name} has {crowded} edges with more than two faces")
    if open_edges:
        found.append(f"{part.name} is open at {open_edges} edges, which is right only for cloth, paper and the like")
    if flat:
        found.append(f"{part.name} has {flat} faces without an area")
    if inside_out != (part.matrix_world.determinant() < 0) and not crowded and not open_edges:
        found.append(f"{part.name} is inside out")
    return found


def loose_parts(parts):
    """Groups of parts that touch neither the ground nor what stands on it, going by their boxes."""
    if len(parts) < 2 or len(parts) > 2000:
        return []
    floor = min(p["low"][2] for p in parts.values())
    size = max(max(p["high"][i] for p in parts.values()) - min(p["low"][i] for p in parts.values()) for i in range(3))
    gap = max(size * 0.002, 1e-4)

    def touch(a, b):
        return all(a["low"][i] - gap <= b["high"][i] and b["low"][i] - gap <= a["high"][i] for i in range(3))

    left = dict(parts)
    groups = []
    while left:
        name, first = left.popitem()
        group, edge = [name], [first]
        while edge:
            at = edge.pop()
            near = [n for n, p in left.items() if touch(at, p)]
            group += near
            edge += [left.pop(n) for n in near]
        groups.append(group)
    if len(groups) < 2:
        return []
    found = []
    for group in groups:
        if min(parts[n]["low"][2] for n in group) > floor + gap and not any(parts[n]["floats"] for n in group):
            names = ", ".join(sorted(group)[:4]) + (" and more" if len(group) > 4 else "")
            found.append(f"{names} touches nothing that stands on the ground")
    return found


def export(path):
    kind = os.path.splitext(path)[1].lower()
    show_metal()
    if kind in {".glb", ".gltf"}:
        form = "GLB" if kind == ".glb" else "GLTF_SEPARATE"
        bpy.ops.export_scene.gltf(filepath=path, export_format=form, use_visible=True, export_apply=True, export_animations=not job.get("calm", False))
    elif kind == ".fbx":
        bpy.ops.export_scene.fbx(filepath=path, use_visible=True, use_mesh_modifiers=True, add_leaf_bones=False)
    elif kind == ".obj":
        show_all_selected()
        bpy.ops.wm.obj_export(filepath=path, export_selected_objects=True, export_pbr_extensions=True)
    elif kind == ".stl":
        show_all_selected()
        bpy.ops.wm.stl_export(filepath=path, export_selected_objects=True)
    else:
        raise ValueError(f"can't export to {kind or 'a file without an extension'}")


def show_all_selected():
    for part in bpy.context.scene.objects:
        part.select_set(part.visible_get())


def open_model(path):
    kind = os.path.splitext(path)[1].lower()
    if kind == ".blend":
        bpy.ops.wm.open_mainfile(filepath=path, load_ui=False)
        return
    empty()
    if kind == ".fbx":
        bpy.ops.wm.fbx_import(filepath=path)
    elif kind in {".glb", ".gltf"}:
        bpy.ops.import_scene.gltf(filepath=path)
    elif kind == ".obj":
        bpy.ops.wm.obj_import(filepath=path)
    elif kind == ".stl":
        bpy.ops.wm.stl_import(filepath=path)
    else:
        raise ValueError(f"can't open {path}")


def empty():
    bpy.ops.wm.read_factory_settings(use_empty=True)
    bpy.context.scene.unit_settings.system = "METRIC"


def run_script(code):
    shapes = types.ModuleType("shapes")
    exec(compile(job["shapes"], "shapes.py", "exec"), shapes.__dict__)
    shapes.ROOT = job.get("root") or ""
    sys.modules["shapes"] = shapes
    names = {"__name__": "__main__", "bpy": bpy, "shapes": shapes, "Vector": Vector}
    exec(compile(code, "script", "exec"), names)


def pack():
    """Puts the files that the model uses into it, as it may be saved elsewhere."""
    for library in bpy.data.libraries:
        report["problems"].append(f"it links to {library.filepath}, which isn't saved with it; use shapes.use for a copy")
    for image in bpy.data.images:
        if image.source == "FILE" and not image.packed_file:
            try:
                image.pack()
            except RuntimeError:
                report["problems"].append(f"the picture {image.filepath} of a material is missing")


def step(what):
    """Tells the owner how far it is."""
    print(f"step: {what}", flush=True)


def work():
    source = job["model"]
    if source and os.path.exists(source):
        open_model(source)
    else:
        empty()
    if job.get("script") is not None:
        report["before"] = describe()[0]
        printed = io.StringIO()
        try:
            with contextlib.redirect_stdout(printed), contextlib.redirect_stderr(printed):
                run_script(job["script"])
        finally:
            report["output"] = printed.getvalue()[-6000:]
        if bpy.context.object and bpy.context.object.mode != "OBJECT":
            bpy.ops.object.mode_set(mode="OBJECT")
    if job.get("describe"):
        report["model"], report["problems"] = describe()
    if job.get("packs"):
        pack()
    if job.get("save"):
        bpy.context.preferences.filepaths.save_version = 0
        bpy.ops.wm.save_as_mainfile(filepath=job["save"], compress=True, copy=True)
    if job.get("export"):
        export(job["export"])
    if job.get("still"):
        still = types.ModuleType("still")
        exec(compile(job["still_code"], "still.py", "exec"), still.__dict__)
        still.work(job["still"], report, step)


try:
    work()
except SystemExit as end:
    report["error"] = f"the script ended itself ({end.code}), so nothing was kept"
except BaseException as error:
    # Only the script's own lines help its author.
    lines = [f for f in traceback.extract_tb(error.__traceback__) if f.filename in {"script", "shapes.py"}]
    if isinstance(error, SyntaxError) and error.filename == "script":
        lines = []
    report["error"] = "".join(f"line {f.lineno} of {f.filename}: " for f in lines) + "".join(traceback.format_exception_only(error)).strip()
with open(job["report"], "w", encoding="utf-8") as file:
    json.dump(report, file)
