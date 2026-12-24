//! The GLSL emitter: typed IR in, one versioned GLSL source per entry point out, for OpenGL.
//!
//! Every value is assigned to a temporary as soon as it is computed, so evaluation order is that
//! of the source whatever GLSL says about the order inside an expression. GLSL has one namespace
//! per resource type, so buffers, images and texture units are numbered densely: buffers and
//! images by their order of binding number (push constants take the slot after the last buffer),
//! texture units by the (texture, sampler) pairs the shader uses, which are reported to the backend.
//! Ray tracing stages and ray queries have no OpenGL equivalent and get an empty source.

use std::collections::{BTreeMap, BTreeSet};
use std::fmt::Write;

use super::ir::*;

/// A texture unit: the texture's binding and the sampler's, if the unit samples through one.
pub(crate) type TextureUnit = (u32, Option<u32>);

pub(crate) struct Glsl {
    /// One source per entry point, in the order of the program's entry functions.
    pub entries: Vec<String>,
    pub texture_units: Vec<TextureUnit>,
}

pub(crate) fn emit(program: &Program) -> Glsl {
    let mut units = Vec::new();
    let entries = program
        .functions
        .iter()
        .enumerate()
        .filter(|(_, f)| f.entry.is_some())
        .map(|(index, _)| emit_entry(program, index, &mut units).unwrap_or_default())
        .collect();
    Glsl {
        entries,
        texture_units: units,
    }
}

/// The expression needs something OpenGL doesn't have.
struct Unsupported;

type R<T> = Result<T, Unsupported>;

struct Emitter<'a> {
    p: &'a Program,
    units: &'a mut Vec<TextureUnit>,
    used_units: BTreeSet<usize>,
    globals: BTreeSet<GlobalId>,
    calls: BTreeSet<FnId>,
    pending: Vec<FnId>,
    out: String,
    depth: usize,
    temps: usize,
    function: FnId,
}

fn emit_entry(p: &Program, index: FnId, units: &mut Vec<TextureUnit>) -> R<String> {
    let entry = p.functions[index].entry.as_ref().ok_or(Unsupported)?;
    if entry.stage.is_ray_tracing() {
        return Err(Unsupported);
    }
    let mut e = Emitter {
        p,
        units,
        used_units: BTreeSet::new(),
        globals: BTreeSet::new(),
        calls: BTreeSet::new(),
        pending: Vec::new(),
        out: String::new(),
        depth: 0,
        temps: 0,
        function: index,
    };
    let mut bodies = BTreeMap::new();
    let main = e.function_body(index)?;
    while let Some(next) = e.pending.pop() {
        let body = e.function_body(next)?;
        bodies.insert(next, body);
    }

    let mut source = String::from("#version 460 core\n");
    if entry.stage != Stage::Compute {
        source.push_str("#if __VERSION__ < 400\n#define fma(a,b,c) ((a)*(b)+(c))\n#endif\n");
    }
    if entry.stage == Stage::Vertex {
        source.push_str("#if __VERSION__ < 460\nuniform uint g1BaseInstance;\n#else\n#define g1BaseInstance uint(gl_BaseInstance)\n#endif\n");
    }
    if entry.stage == Stage::Compute {
        let [x, y, z] = entry.workgroup_size;
        let _ = writeln!(
            source,
            "layout(local_size_x = {x}, local_size_y = {y}, local_size_z = {z}) in;"
        );
    }
    e.declare_structs(&mut source)?;
    e.declare_globals(&mut source)?;
    declare_io(&mut source, entry);
    for &id in bodies.keys() {
        let _ = writeln!(source, "{};", e.signature(id)?);
    }
    for (id, body) in &bodies {
        let _ = write!(source, "{} {{\n{body}}}\n", e.signature(*id)?);
    }
    let _ = write!(source, "void main() {{\n{main}}}\n");
    Ok(source)
}

/// A name that can't clash with a GLSL keyword, built-in or reserved `__`.
fn ident(prefix: &str, id: usize, name: &str) -> String {
    let mut out = format!("{prefix}{id}_");
    for c in name.chars() {
        if !(c == '_' && out.ends_with('_')) {
            out.push(c);
        }
    }
    out
}

fn field_name(index: usize, name: &str) -> String {
    ident("m", index, name)
}

fn io_name(stage: Stage, input: bool, location: u32) -> String {
    let prefix = match (stage, input) {
        (Stage::Vertex, true) => "in_",
        (Stage::Fragment, false) => "out_",
        _ => "vary_",
    };
    format!("{prefix}{location}")
}

fn declare_io(source: &mut String, entry: &EntryInfo) {
    let inputs = entry.params.iter().flat_map(|p| &p.vars);
    for (var, input) in inputs
        .map(|v| (v, true))
        .chain(entry.outputs.iter().map(|v| (v, false)))
    {
        let IoBinding::Location(location) = var.binding else {
            continue;
        };
        let between_stages =
            (input && entry.stage == Stage::Fragment) || (!input && entry.stage == Stage::Vertex);
        let flat = if between_stages && var.ty.is_int_like() {
            "flat "
        } else {
            ""
        };
        if !between_stages {
            let _ = write!(source, "layout(location = {location}) ");
        }
        let _ = writeln!(
            source,
            "{flat}{} {} {};",
            if input { "in" } else { "out" },
            base_type(&var.ty),
            io_name(entry.stage, input, location)
        );
    }
}

/// The name of a type that is not a struct or array.
fn base_type(ty: &Ty) -> String {
    match ty {
        Ty::Bool => "bool".into(),
        Ty::I32 => "int".into(),
        Ty::U32 => "uint".into(),
        Ty::F32 => "float".into(),
        Ty::Vec(Scalar::F32, n) => format!("vec{n}"),
        Ty::Vec(Scalar::I32, n) => format!("ivec{n}"),
        Ty::Vec(Scalar::U32, n) => format!("uvec{n}"),
        Ty::Mat(n) => format!("mat{n}"),
        _ => "void".into(),
    }
}

fn image_format(format: ImageFormat) -> (&'static str, &'static str) {
    match format {
        ImageFormat::Rgba8 => ("rgba8", "image2D"),
        ImageFormat::Rgba16f => ("rgba16f", "image2D"),
        ImageFormat::Rgba32f => ("rgba32f", "image2D"),
        ImageFormat::R32f => ("r32f", "image2D"),
        ImageFormat::R32u => ("r32ui", "uimage2D"),
        ImageFormat::Rg32f => ("rg32f", "image2D"),
    }
}

/// Whether std140 preserves the std430 member offsets of this block.
fn uniform_layout(p: &Program, ty: &Ty) -> bool {
    match ty {
        Ty::Mat(2) => false,
        Ty::Array(element, _) => {
            super::layout::align_size(p, element).0 == 16 && uniform_layout(p, element)
        }
        Ty::Struct(id) => p.structs[*id].fields.iter().all(|field| {
            (!matches!(field.ty, Ty::Struct(_)) || super::layout::align_size(p, &field.ty).0 == 16)
                && uniform_layout(p, &field.ty)
        }),
        _ => true,
    }
}

fn buffer_binding(kind: GlobalKind) -> Option<u32> {
    match kind {
        GlobalKind::Storage { binding, .. } | GlobalKind::Uniform { binding } => Some(binding),
        _ => None,
    }
}

fn image_binding(kind: GlobalKind) -> Option<u32> {
    match kind {
        GlobalKind::StorageTexture { binding, .. } => Some(binding),
        _ => None,
    }
}

impl Emitter<'_> {
    fn ty(&self, ty: &Ty) -> R<String> {
        Ok(match ty {
            Ty::Struct(id) => ident("S", *id, &self.p.structs[*id].name),
            Ty::Array(element, count) => {
                let element = self.ty(element)?;
                // Dimensions are written outermost first: `float[3][4]` holds three `float[4]`.
                match element.find('[') {
                    Some(at) => format!("{}[{count}]{}", &element[..at], &element[at..]),
                    None => format!("{element}[{count}]"),
                }
            }
            Ty::RuntimeArray(element) => {
                let element = self.ty(element)?;
                match element.find('[') {
                    Some(at) => format!("{}[]{}", &element[..at], &element[at..]),
                    None => format!("{element}[]"),
                }
            }
            Ty::Texture2D | Ty::Sampler | Ty::StorageTexture(_) | Ty::Accel | Ty::RayQuery => {
                return Err(Unsupported);
            }
            other => base_type(other),
        })
    }

    /// Every struct, each after the structs it contains.
    fn declare_structs(&self, source: &mut String) -> R<()> {
        let mut done = vec![false; self.p.structs.len()];
        for id in 0..self.p.structs.len() {
            self.declare_struct(id, &mut done, source)?;
        }
        Ok(())
    }

    fn declare_struct(&self, id: usize, done: &mut [bool], source: &mut String) -> R<()> {
        if std::mem::replace(&mut done[id], true) {
            return Ok(());
        }
        let info = &self.p.structs[id];
        for field in &info.fields {
            let mut ty = &field.ty;
            while let Ty::Array(element, _) | Ty::RuntimeArray(element) = ty {
                ty = element;
            }
            if let Ty::Struct(inner) = ty {
                self.declare_struct(*inner, done, source)?;
            }
        }
        let _ = writeln!(source, "struct {} {{", ident("S", id, &info.name));
        for (index, field) in info.fields.iter().enumerate() {
            let _ = writeln!(
                source,
                "    {} {};",
                self.ty(&field.ty)?,
                field_name(index, &field.name)
            );
        }
        source.push_str("};\n");
        Ok(())
    }

    /// The position of `binding` among the bindings `of` selects, in binding order.
    fn slot(&self, binding: u32, of: fn(GlobalKind) -> Option<u32>) -> usize {
        let globals = self.p.globals.iter();
        globals
            .filter_map(|g| of(g.kind))
            .filter(|b| *b < binding)
            .count()
    }

    fn declare_globals(&self, source: &mut String) -> R<()> {
        for &id in &self.globals {
            let global = &self.p.globals[id];
            let name = ident("g", id, &global.name);
            match global.kind {
                GlobalKind::Storage { .. } | GlobalKind::Uniform { .. } | GlobalKind::Push => {
                    let slot = match buffer_binding(global.kind) {
                        Some(binding) => self.slot(binding, buffer_binding),
                        None => self.slot(u32::MAX, buffer_binding),
                    };
                    let access = match global.kind {
                        GlobalKind::Storage {
                            read_only: false, ..
                        } => "coherent",
                        _ => "readonly",
                    };
                    let member = match &global.ty {
                        Ty::RuntimeArray(element) => {
                            let element = self.ty(element)?;
                            match element.find('[') {
                                Some(at) => {
                                    format!("{} {name}[]{}", &element[..at], &element[at..])
                                }
                                None => format!("{element} {name}[]"),
                            }
                        }
                        ty => format!("{} {name}", self.ty(ty)?),
                    };
                    source.push_str("#if __VERSION__ < 430\n");
                    if matches!(global.kind, GlobalKind::Push | GlobalKind::Uniform { .. })
                        && uniform_layout(self.p, &global.ty)
                    {
                        let _ = writeln!(source, "layout(std140) uniform U{slot} {{ {member}; }};");
                    } else {
                        source.push_str("#error G1_REQUIRES_430\n");
                    }
                    source.push_str("#else\n");
                    let _ = writeln!(
                        source,
                        "layout(std430, binding = {slot}) {access} buffer B{id} {{ {member}; }};\n#endif"
                    );
                }
                GlobalKind::Workgroup => {
                    let _ = writeln!(source, "shared {} {name};", self.ty(&global.ty)?);
                }
                GlobalKind::StorageTexture { binding, format } => {
                    let slot = self.slot(binding, image_binding);
                    let (qualifier, ty) = image_format(format);
                    let _ = writeln!(
                        source,
                        "layout({qualifier}, binding = {slot}) coherent uniform {ty} {name};"
                    );
                }
                GlobalKind::Texture { .. } | GlobalKind::Sampler { .. } => {}
                GlobalKind::Accel { .. }
                | GlobalKind::Payload { .. }
                | GlobalKind::IncomingPayload { .. }
                | GlobalKind::HitAttribute => return Err(Unsupported),
            }
        }
        for &unit in &self.used_units {
            let _ = writeln!(
                source,
                "#if __VERSION__ >= 430\nlayout(binding = {unit})\n#endif\nuniform sampler2D t{unit};"
            );
        }
        Ok(())
    }

    fn signature(&self, id: FnId) -> R<String> {
        let function = &self.p.functions[id];
        let mut params = Vec::new();
        for &local in &function.params {
            let info = &function.locals[local];
            params.push(format!(
                "{} {}",
                self.ty(&info.ty)?,
                ident("l", local, &info.name)
            ));
        }
        Ok(format!(
            "{} {}({})",
            self.ty(&function.ret)?,
            ident("f", id, &function.name),
            params.join(", ")
        ))
    }

    fn line(&mut self, text: &str) {
        for _ in 0..self.depth {
            self.out.push_str("    ");
        }
        self.out.push_str(text);
        self.out.push('\n');
    }

    fn open(&mut self, head: &str) {
        self.line(&format!("{head}{{"));
        self.depth += 1;
    }

    fn close(&mut self) {
        self.depth -= 1;
        self.line("}");
    }

    /// Declares a new temporary, initialized with `value` if there is one.
    fn temp(&mut self, ty: &Ty, value: Option<&str>) -> R<String> {
        self.temps += 1;
        let name = format!("v{}", self.temps);
        let ty = self.ty(ty)?;
        match value {
            Some(value) => self.line(&format!("{ty} {name} = {value};")),
            None => self.line(&format!("{ty} {name};")),
        }
        Ok(name)
    }

    fn local_name(&self, id: LocalId) -> String {
        ident("l", id, &self.p.functions[self.function].locals[id].name)
    }

    fn function_body(&mut self, id: FnId) -> R<String> {
        self.function = id;
        self.out = String::new();
        self.depth = 1;
        let p = self.p;
        let function = &p.functions[id];
        if let Some(entry) = &function.entry {
            for param in &entry.params {
                let parts: Vec<String> = param
                    .vars
                    .iter()
                    .map(|v| input_value(entry.stage, v))
                    .collect();
                let ty = self.ty(&function.locals[param.local].ty)?;
                let whole = param.vars.len() == 1 && param.vars[0].path.is_empty();
                let value = if whole {
                    parts[0].clone()
                } else {
                    format!("{ty}({})", parts.join(", "))
                };
                let name = self.local_name(param.local);
                self.line(&format!("{ty} {name} = {value};"));
            }
        }
        let tail = self.block(&function.body)?;
        if tail.is_some() {
            self.finish_return(tail)?;
        }
        Ok(std::mem::take(&mut self.out))
    }

    fn finish_return(&mut self, value: Option<String>) -> R<()> {
        let p = self.p;
        let Some(entry) = &p.functions[self.function].entry else {
            match value {
                Some(value) => self.line(&format!("return {value};")),
                None => self.line("return;"),
            }
            return Ok(());
        };
        if let Some(value) = value {
            for var in &entry.outputs {
                let part = match var.path.first() {
                    Some(&field) => {
                        let Ty::Struct(id) = p.functions[self.function].ret else {
                            return Err(Unsupported);
                        };
                        let name = &p.structs[id].fields[field as usize].name;
                        format!("{value}.{}", field_name(field as usize, name))
                    }
                    None => value.clone(),
                };
                let target = match var.binding {
                    IoBinding::Location(location) => io_name(entry.stage, false, location),
                    IoBinding::Builtin(Builtin::FragDepth) => "gl_FragDepth".into(),
                    IoBinding::Builtin(_) => "gl_Position".into(),
                };
                self.line(&format!("{target} = {part};"));
                if target == "gl_Position" {
                    self.line("#if __VERSION__ < 460\n    gl_Position.z = 2.0 * gl_Position.z - gl_Position.w;\n#endif");
                }
            }
        }
        self.line("return;");
        Ok(())
    }

    /// Emits the statements and returns the value of the tail expression, if it has one.
    fn block(&mut self, block: &Block) -> R<Option<String>> {
        for stmt in &block.stmts {
            self.stmt(stmt)?;
        }
        match &block.tail {
            Some(tail) => {
                let value = self.value(tail)?;
                Ok((tail.ty != Ty::Void).then_some(value))
            }
            None => Ok(None),
        }
    }

    fn scoped(&mut self, block: &Block, into: Option<&str>) -> R<()> {
        if let (Some(value), Some(target)) = (self.block(block)?, into) {
            self.line(&format!("{target} = {value};"));
        }
        Ok(())
    }

    fn if_stmt(
        &mut self,
        cond: &Expr,
        then: &Block,
        otherwise: Option<&Block>,
        into: Option<&str>,
    ) -> R<()> {
        let cond = self.value(cond)?;
        self.open(&format!("if ({cond}) "));
        self.scoped(then, into)?;
        if let Some(otherwise) = otherwise {
            self.depth -= 1;
            self.line("} else {");
            self.depth += 1;
            self.scoped(otherwise, into)?;
        }
        self.close();
        Ok(())
    }

    fn stmt(&mut self, stmt: &Stmt) -> R<()> {
        match stmt {
            Stmt::Let(local, expr) => {
                let value = self.value(expr)?;
                let ty = self.ty(&expr.ty)?;
                let name = self.local_name(*local);
                self.line(&format!("{ty} {name} = {value};"));
            }
            Stmt::Assign(target, value) => {
                let value = self.value(value)?;
                let place = self.place(target)?;
                self.line(&format!("{place} = {value};"));
            }
            Stmt::Expr(expr) => {
                self.value(expr)?;
            }
            Stmt::If(cond, then, otherwise) => {
                self.if_stmt(cond, then, otherwise.as_ref(), None)?;
            }
            Stmt::While(cond, body) => {
                self.open("for (;;) ");
                let cond = self.value(cond)?;
                self.line(&format!("if (!{cond}) break;"));
                self.scoped(body, None)?;
                self.close();
            }
            Stmt::Loop(body) => {
                self.open("for (;;) ");
                self.scoped(body, None)?;
                self.close();
            }
            Stmt::For {
                var,
                from,
                to,
                inclusive,
                body,
            } => {
                let start = self.value(from)?;
                let end = self.value(to)?;
                let ty = self.ty(&from.ty)?;
                let name = self.local_name(*var);
                let compare = if *inclusive { "<=" } else { "<" };
                self.line(&format!("{ty} {name} = {start};"));
                // The step is in the header so `continue` runs it.
                self.open(&format!("for (;; {name} += {ty}(1)) "));
                self.line(&format!("if (!({name} {compare} {end})) break;"));
                self.scoped(body, None)?;
                self.close();
            }
            Stmt::Break => self.line("break;"),
            Stmt::Continue => self.line("continue;"),
            Stmt::Return(value) => {
                let value = match value {
                    Some(expr) => Some(self.value(expr)?),
                    None => None,
                };
                self.finish_return(value)?;
            }
            Stmt::Discard => self.line("discard;"),
        }
        Ok(())
    }

    /// Something that can be assigned to; indices are evaluated here.
    fn place(&mut self, expr: &Expr) -> R<String> {
        Ok(match &expr.kind {
            ExprKind::Local(id) => self.local_name(*id),
            ExprKind::Global(id) => {
                self.globals.insert(*id);
                ident("g", *id, &self.p.globals[*id].name)
            }
            ExprKind::Field(base, index) => {
                let Ty::Struct(id) = base.ty else {
                    return Err(Unsupported);
                };
                let name = &self.p.structs[id].fields[*index as usize].name;
                let field = field_name(*index as usize, name);
                format!("{}.{field}", self.place(base)?)
            }
            ExprKind::Index(base, index) => {
                let base = self.place(base)?;
                let index = self.value(index)?;
                format!("{base}[{index}]")
            }
            ExprKind::Swizzle(base, lanes) if lanes.len() == 1 => {
                format!("{}.{}", self.place(base)?, swizzle(lanes))
            }
            _ => self.value(expr)?,
        })
    }

    /// The expression's value as a literal or temporary.
    fn value(&mut self, expr: &Expr) -> R<String> {
        let ty = &expr.ty;
        let text = match &expr.kind {
            ExprKind::Bool(v) => return Ok(v.to_string()),
            ExprKind::I32(v) if *v >= 0 => return Ok(v.to_string()),
            ExprKind::I32(v) => return Ok(format!("int({}u)", *v as u32)),
            ExprKind::U32(v) => return Ok(format!("{v}u")),
            ExprKind::F32(v) if v.is_finite() && v.is_sign_positive() => {
                return Ok(format!("{v:?}"));
            }
            ExprKind::F32(v) => return Ok(format!("uintBitsToFloat({}u)", v.to_bits())),
            ExprKind::Local(_)
            | ExprKind::Global(_)
            | ExprKind::Field(..)
            | ExprKind::Index(..) => self.place(expr)?,
            ExprKind::Swizzle(base, lanes) => {
                let base_value = self.value(base)?;
                if base.ty.is_vector() {
                    format!("{base_value}.{}", swizzle(lanes))
                } else {
                    return Err(Unsupported);
                }
            }
            ExprKind::Unary(op, operand) => {
                let value = self.value(operand)?;
                let op = match (op, &operand.ty) {
                    (UnOp::Neg, _) => "-",
                    (UnOp::Not, Ty::Bool) => "!",
                    (UnOp::Not, _) => "~",
                };
                format!("{op}{value}")
            }
            ExprKind::Binary(op, lhs, rhs) if matches!(op, BinOp::And | BinOp::Or) => {
                let a = self.value(lhs)?;
                let result = self.temp(ty, Some(&a))?;
                let not = if *op == BinOp::And { "" } else { "!" };
                self.open(&format!("if ({not}{result}) "));
                let b = self.value(rhs)?;
                self.line(&format!("{result} = {b};"));
                self.close();
                return Ok(result);
            }
            ExprKind::Binary(op, lhs, rhs) => {
                let a = self.value(lhs)?;
                let b = self.value(rhs)?;
                binary(*op, &a, &b, &lhs.ty)
            }
            ExprKind::Construct(parts) => {
                let parts = self.values(parts)?;
                format!("{}({})", self.ty(ty)?, parts.join(", "))
            }
            ExprKind::Cast(inner) => {
                let value = self.value(inner)?;
                format!("{}({value})", self.ty(ty)?)
            }
            ExprKind::Call(id, args) => {
                let args = self.values(args)?;
                if self.calls.insert(*id) {
                    self.pending.push(*id);
                }
                let name = ident("f", *id, &self.p.functions[*id].name);
                let call = format!("{name}({})", args.join(", "));
                if *ty == Ty::Void {
                    self.line(&format!("{call};"));
                    return Ok(String::new());
                }
                call
            }
            ExprKind::Intrinsic(intrinsic, args) => return self.intrinsic(*intrinsic, args, ty),
            ExprKind::If(cond, then, otherwise) => {
                if *ty == Ty::Void {
                    self.if_stmt(cond, then, Some(otherwise), None)?;
                    return Ok(String::new());
                }
                let result = self.temp(ty, None)?;
                self.if_stmt(cond, then, Some(otherwise), Some(&result))?;
                return Ok(result);
            }
            ExprKind::Block(block) => {
                if *ty == Ty::Void {
                    self.open("");
                    self.scoped(block, None)?;
                    self.close();
                    return Ok(String::new());
                }
                let result = self.temp(ty, None)?;
                self.open("");
                self.scoped(block, Some(&result))?;
                self.close();
                return Ok(result);
            }
        };
        self.temp(ty, Some(&text))
    }

    fn values(&mut self, exprs: &[Expr]) -> R<Vec<String>> {
        exprs.iter().map(|e| self.value(e)).collect()
    }

    /// The unit that pairs the texture global with the sampler global.
    fn unit(&mut self, texture: &Expr, sampler: Option<&Expr>) -> R<String> {
        let binding = |expr: &Expr| match expr.kind {
            ExprKind::Global(id) => match self.p.globals[id].kind {
                GlobalKind::Texture { binding } | GlobalKind::Sampler { binding } => Ok(binding),
                _ => Err(Unsupported),
            },
            _ => Err(Unsupported),
        };
        let pair = (binding(texture)?, sampler.map(binding).transpose()?);
        let unit = match self.units.iter().position(|u| *u == pair) {
            Some(unit) => unit,
            None => {
                self.units.push(pair);
                self.units.len() - 1
            }
        };
        self.used_units.insert(unit);
        Ok(format!("t{unit}"))
    }

    fn intrinsic(&mut self, intrinsic: Intrinsic, args: &[Expr], ty: &Ty) -> R<String> {
        let text = match intrinsic {
            Intrinsic::Builtin(builtin) => builtin_value(builtin)?.to_string(),
            Intrinsic::Std(op) => {
                let args = self.values(args)?;
                let call = |name: &str| format!("{name}({})", args.join(", "));
                match op {
                    StdOp::Atan2 => call("atan"),
                    StdOp::InverseSqrt => call("inversesqrt"),
                    other => call(&format!("{other:?}").to_lowercase()),
                }
            }
            Intrinsic::Dot => format!("dot({})", self.values(args)?.join(", ")),
            Intrinsic::Transpose => format!("transpose({})", self.values(args)?.join(", ")),
            Intrinsic::Select => {
                let v = self.values(args)?;
                format!("{} ? {} : {}", v[0], v[1], v[2])
            }
            Intrinsic::BitsToFloat => {
                format!("uintBitsToFloat({})", self.values(args)?.join(", "))
            }
            Intrinsic::FloatToBits => {
                format!("floatBitsToUint({})", self.values(args)?.join(", "))
            }
            Intrinsic::ArrayLen => format!("uint({}.length())", self.place(&args[0])?),
            Intrinsic::Sample | Intrinsic::SampleLod => {
                let unit = self.unit(&args[0], Some(&args[1]))?;
                let rest = self.values(&args[2..])?;
                let name = if intrinsic == Intrinsic::Sample {
                    "texture"
                } else {
                    "textureLod"
                };
                format!("{name}({unit}, {})", rest.join(", "))
            }
            Intrinsic::Texel => {
                let unit = self.unit(&args[0], None)?;
                let rest = self.values(&args[1..])?;
                format!("texelFetch({unit}, ivec2({}), {})", rest[0], rest[1])
            }
            Intrinsic::TextureSize => {
                let unit = self.unit(&args[0], None)?;
                let level = self.value(&args[1])?;
                format!("uvec2(textureSize({unit}, int({level})))")
            }
            Intrinsic::ImageLoad => {
                let image = self.place(&args[0])?;
                let coord = self.value(&args[1])?;
                format!("imageLoad({image}, ivec2({coord}))")
            }
            Intrinsic::ImageStore => {
                let image = self.place(&args[0])?;
                let coord = self.value(&args[1])?;
                let value = self.value(&args[2])?;
                self.line(&format!("imageStore({image}, ivec2({coord}), {value});"));
                return Ok(String::new());
            }
            Intrinsic::ImageSize => format!("uvec2(imageSize({}))", self.place(&args[0])?),
            Intrinsic::Atomic(op) => {
                let place = self.place(&args[0])?;
                let value = self.value(&args[1])?;
                format!("atomic{op:?}({place}, {value})")
            }
            Intrinsic::WorkgroupBarrier => {
                self.line("memoryBarrierShared();");
                self.line("barrier();");
                return Ok(String::new());
            }
            Intrinsic::StorageBarrier => {
                self.line("memoryBarrier();");
                self.line("barrier();");
                return Ok(String::new());
            }
            Intrinsic::TraceRay
            | Intrinsic::ReportIntersection
            | Intrinsic::IgnoreIntersection
            | Intrinsic::TerminateRay
            | Intrinsic::RayQueryInit
            | Intrinsic::RayQueryProceed
            | Intrinsic::RayQueryCommittedT
            | Intrinsic::RayQueryCommittedKind
            | Intrinsic::RayQueryCandidateKind
            | Intrinsic::RayQueryCommittedBarycentrics
            | Intrinsic::RayQueryCommittedInstanceCustomIndex
            | Intrinsic::RayQueryCommittedPrimitiveId
            | Intrinsic::RayQueryConfirm
            | Intrinsic::RayQueryTerminate => return Err(Unsupported),
        };
        self.temp(ty, Some(&text))
    }
}

fn input_value(stage: Stage, var: &IoVar) -> String {
    match var.binding {
        IoBinding::Location(location) => io_name(stage, true, location),
        IoBinding::Builtin(Builtin::FrontFacing) => "gl_FrontFacing".into(),
        IoBinding::Builtin(_) => "gl_FragCoord".into(),
    }
}

fn swizzle(lanes: &[u8]) -> String {
    lanes
        .iter()
        .map(|l| ['x', 'y', 'z', 'w'][*l as usize])
        .collect()
}

/// `%` keeps the sign of the dividend, which GLSL leaves undefined for negative operands.
fn binary(op: BinOp, a: &str, b: &str, operand: &Ty) -> String {
    let symbol = match op {
        BinOp::Rem => {
            return match operand.scalar() {
                Some(Scalar::F32) => format!("{a} - {b} * trunc({a} / {b})"),
                Some(Scalar::I32) => format!("{a} - ({a} / {b}) * {b}"),
                _ => format!("{a} % {b}"),
            };
        }
        BinOp::Add => "+",
        BinOp::Sub => "-",
        BinOp::Mul => "*",
        BinOp::Div => "/",
        BinOp::BitAnd => "&",
        BinOp::BitOr => "|",
        BinOp::BitXor => "^",
        BinOp::Shl => "<<",
        BinOp::Shr => ">>",
        BinOp::Eq => "==",
        BinOp::Ne => "!=",
        BinOp::Lt => "<",
        BinOp::Le => "<=",
        BinOp::Gt => ">",
        BinOp::Ge => ">=",
        BinOp::And => "&&",
        BinOp::Or => "||",
    };
    format!("{a} {symbol} {b}")
}

fn builtin_value(builtin: Builtin) -> R<&'static str> {
    Ok(match builtin {
        Builtin::GlobalInvocationId => "gl_GlobalInvocationID",
        Builtin::LocalInvocationId => "gl_LocalInvocationID",
        Builtin::WorkgroupId => "gl_WorkGroupID",
        Builtin::NumWorkgroups => "gl_NumWorkGroups",
        Builtin::LocalInvocationIndex => "gl_LocalInvocationIndex",
        Builtin::VertexIndex => "uint(gl_VertexID)",
        Builtin::InstanceIndex => "(uint(gl_InstanceID) + g1BaseInstance)",
        Builtin::FrontFacing => "gl_FrontFacing",
        Builtin::FragCoord => "gl_FragCoord",
        _ => return Err(Unsupported),
    })
}
