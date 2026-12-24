//! The checker: turns the syntax tree into typed IR. It resolves names and types, retypes
//! untyped integer literals from context, picks the operator for every operand type, flattens
//! shader inputs and outputs, and checks that each entry point only uses what its stage allows.

use std::collections::{HashMap, HashSet};

use super::ast::{self, ArrayLen, AttrArg, TypeExpr};
use super::intrinsics;
use super::ir::*;
use super::lex::{Result, error};

pub(crate) struct Signature {
    pub params: Vec<Ty>,
    pub ret: Ty,
}

pub(crate) struct Checker {
    pub structs: Vec<StructInfo>,
    struct_ids: HashMap<String, usize>,
    pub globals: Vec<Global>,
    global_ids: HashMap<String, usize>,
    consts: HashMap<String, (Ty, ast::Expr)>,
    pub sigs: Vec<Signature>,
    fn_ids: HashMap<String, FnId>,
}

#[derive(Clone, Debug, PartialEq)]
pub(crate) enum Use {
    Builtin(Builtin),
    Intrinsic(Intrinsic),
    Global(GlobalId),
    Discard,
    ImplicitLod,
}

pub(crate) struct FnCtx {
    pub locals: Vec<Local>,
    scopes: Vec<Vec<(String, LocalId)>>,
    pub ret: Ty,
    pub loops: usize,
    pub calls: HashSet<FnId>,
    pub uses: Vec<(Use, usize)>,
}

impl FnCtx {
    fn new(ret: Ty) -> FnCtx {
        FnCtx {
            locals: Vec::new(),
            scopes: vec![Vec::new()],
            ret,
            loops: 0,
            calls: HashSet::new(),
            uses: Vec::new(),
        }
    }

    pub(crate) fn declare(&mut self, name: &str, ty: Ty, mutable: bool) -> LocalId {
        let id = self.locals.len();
        self.locals.push(Local {
            name: name.to_string(),
            ty,
            mutable,
        });
        self.scopes
            .last_mut()
            .expect("a scope is always open")
            .push((name.to_string(), id));
        id
    }

    fn lookup(&self, name: &str) -> Option<LocalId> {
        self.scopes
            .iter()
            .rev()
            .flat_map(|scope| scope.iter().rev())
            .find(|(n, _)| n == name)
            .map(|(_, id)| *id)
    }
}

pub(crate) fn check(module: ast::Module) -> Result<Program> {
    let mut checker = Checker {
        structs: Vec::new(),
        struct_ids: HashMap::new(),
        globals: Vec::new(),
        global_ids: HashMap::new(),
        consts: HashMap::new(),
        sigs: Vec::new(),
        fn_ids: HashMap::new(),
    };
    checker.declare_structs(&module)?;
    checker.declare_consts(&module)?;
    checker.declare_statics(&module)?;
    let fns: Vec<&ast::FnDef> = module
        .items
        .iter()
        .filter_map(|item| match item {
            ast::Item::Fn(f) => Some(f),
            _ => None,
        })
        .collect();
    checker.declare_signatures(&fns)?;
    let mut functions = Vec::new();
    let mut contexts = Vec::new();
    for (id, def) in fns.iter().enumerate() {
        let (function, ctx) = checker.check_fn(id, def)?;
        functions.push(function);
        contexts.push(ctx);
    }
    checker.check_recursion(&contexts, &fns)?;
    checker.check_stage_uses(&functions, &contexts, &fns)?;
    Ok(Program {
        name: module.name,
        public: module.public,
        structs: checker.structs,
        globals: checker.globals,
        functions,
    })
}

fn attr<'a>(attrs: &'a [ast::Attr], name: &str) -> Option<&'a ast::Attr> {
    attrs.iter().find(|a| a.name == name)
}

fn int_arg(attr: &ast::Attr, index: usize) -> Result<u32> {
    match attr.args.get(index) {
        Some(AttrArg::Int(value)) => Ok(*value as u32),
        _ => error(
            attr.tok,
            format!("`{}` needs an integer argument", attr.name),
        ),
    }
}

fn builtin_by_name(name: &str) -> Option<Builtin> {
    Some(match name {
        "position" => Builtin::Position,
        "frag_depth" => Builtin::FragDepth,
        _ => return None,
    })
}

impl Checker {
    pub(crate) fn resolve_type(&self, ty: &TypeExpr, runtime_ok: bool) -> Result<Ty> {
        match ty {
            TypeExpr::Named(name, tok) => self.named_type(name, *tok),
            TypeExpr::Array(element, len, tok) => {
                let element = self.resolve_type(element, false)?;
                if element.is_opaque() {
                    return error(*tok, "arrays can't hold textures, samplers or ray queries");
                }
                let len = match len {
                    ArrayLen::Lit(len) => *len,
                    ArrayLen::Named(name) => match self.consts.get(name) {
                        Some((
                            Ty::U32 | Ty::I32,
                            ast::Expr {
                                kind: ast::ExprKind::Int(v, _),
                                ..
                            },
                        )) => *v as u32,
                        _ => return error(*tok, format!("`{name}` is not an integer constant")),
                    },
                };
                if len == 0 {
                    return error(*tok, "arrays need a length above 0");
                }
                Ok(Ty::Array(Box::new(element), len))
            }
            TypeExpr::RuntimeArray(element, tok) => {
                if !runtime_ok {
                    return error(
                        *tok,
                        "arrays without a length are only allowed as a storage buffer",
                    );
                }
                let element = self.resolve_type(element, false)?;
                Ok(Ty::RuntimeArray(Box::new(element)))
            }
        }
    }

    fn named_type(&self, name: &str, tok: usize) -> Result<Ty> {
        Ok(match name {
            "bool" => Ty::Bool,
            "i32" => Ty::I32,
            "u32" => Ty::U32,
            "f32" => Ty::F32,
            "vec2" => Ty::Vec(Scalar::F32, 2),
            "vec3" => Ty::Vec(Scalar::F32, 3),
            "vec4" => Ty::Vec(Scalar::F32, 4),
            "ivec2" => Ty::Vec(Scalar::I32, 2),
            "ivec3" => Ty::Vec(Scalar::I32, 3),
            "ivec4" => Ty::Vec(Scalar::I32, 4),
            "uvec2" => Ty::Vec(Scalar::U32, 2),
            "uvec3" => Ty::Vec(Scalar::U32, 3),
            "uvec4" => Ty::Vec(Scalar::U32, 4),
            "mat2" => Ty::Mat(2),
            "mat3" => Ty::Mat(3),
            "mat4" => Ty::Mat(4),
            "Texture2D" => Ty::Texture2D,
            "Sampler" => Ty::Sampler,
            "StorageTexture2D" => Ty::StorageTexture(ImageFormat::Rgba8),
            "Accel" => Ty::Accel,
            "RayQuery" => Ty::RayQuery,
            _ => match self.struct_ids.get(name) {
                Some(id) => Ty::Struct(*id),
                None => return error(tok, format!("unknown type `{name}`")),
            },
        })
    }

    fn declare_structs(&mut self, module: &ast::Module) -> Result<()> {
        for item in &module.items {
            if let ast::Item::Struct(def) = item {
                if self.struct_ids.contains_key(&def.name) {
                    return error(def.tok, format!("`{}` is declared twice", def.name));
                }
                let mut fields: Vec<FieldInfo> = Vec::new();
                for field in &def.fields {
                    if fields.iter().any(|f| f.name == field.name) {
                        return error(
                            field.tok,
                            format!("field `{}` is declared twice", field.name),
                        );
                    }
                    let ty = self.resolve_type(&field.ty, false)?;
                    if ty.is_opaque() {
                        return error(
                            field.tok,
                            "structs can't hold textures, samplers or ray queries",
                        );
                    }
                    let location = match attr(&field.attrs, "location") {
                        Some(a) => Some(int_arg(a, 0)?),
                        None => None,
                    };
                    let builtin = match attr(&field.attrs, "builtin") {
                        Some(a) => match a.args.first() {
                            Some(AttrArg::Ident(name)) => match builtin_by_name(name) {
                                Some(b) => Some(b),
                                None => return error(a.tok, format!("unknown builtin `{name}`")),
                            },
                            _ => return error(a.tok, "`builtin` needs a name"),
                        },
                        None => None,
                    };
                    for a in &field.attrs {
                        if a.name != "location" && a.name != "builtin" {
                            return error(a.tok, format!("unknown field attribute `{}`", a.name));
                        }
                    }
                    fields.push(FieldInfo {
                        name: field.name.clone(),
                        ty,
                        location,
                        builtin,
                    });
                }
                self.struct_ids.insert(def.name.clone(), self.structs.len());
                self.structs.push(StructInfo {
                    name: def.name.clone(),
                    public: def.public,
                    fields,
                });
            }
        }
        Ok(())
    }

    fn declare_consts(&mut self, module: &ast::Module) -> Result<()> {
        for item in &module.items {
            if let ast::Item::Const(def) = item {
                let ty = self.resolve_type(&def.ty, false)?;
                self.consts
                    .insert(def.name.clone(), (ty, def.value.clone()));
            }
        }
        Ok(())
    }

    fn declare_statics(&mut self, module: &ast::Module) -> Result<()> {
        let mut bindings: HashMap<u32, String> = HashMap::new();
        let mut has_push = false;
        for item in &module.items {
            let ast::Item::Static(def) = item else {
                continue;
            };
            if self.global_ids.contains_key(&def.name) || self.consts.contains_key(&def.name) {
                return error(def.tok, format!("`{}` is declared twice", def.name));
            }
            let Some(a) = def.attrs.first() else {
                return error(
                    def.tok,
                    "a static needs an attribute such as `#[storage(0)]`",
                );
            };
            if def.attrs.len() > 1 {
                return error(def.attrs[1].tok, "a static takes one attribute");
            }
            let mut ty = self.resolve_type(&def.ty, a.name == "storage")?;
            let kind = match a.name.as_str() {
                "storage" => {
                    let read_only = matches!(a.args.get(1), Some(AttrArg::Ident(w)) if w == "read");
                    self.check_buffer_type(&ty, def.tok)?;
                    GlobalKind::Storage {
                        binding: int_arg(a, 0)?,
                        read_only,
                    }
                }
                "uniform" => {
                    self.check_buffer_type(&ty, def.tok)?;
                    GlobalKind::Uniform {
                        binding: int_arg(a, 0)?,
                    }
                }
                "push" => {
                    if has_push {
                        return error(def.tok, "a shader has one push constant block");
                    }
                    has_push = true;
                    self.check_buffer_type(&ty, def.tok)?;
                    GlobalKind::Push
                }
                "workgroup" => {
                    if ty.is_opaque() || matches!(ty, Ty::RuntimeArray(_)) {
                        return error(def.tok, "workgroup memory needs a sized plain type");
                    }
                    GlobalKind::Workgroup
                }
                "texture" => {
                    self.expect_type(&ty, &Ty::Texture2D, def.tok)?;
                    GlobalKind::Texture {
                        binding: int_arg(a, 0)?,
                    }
                }
                "sampler" => {
                    self.expect_type(&ty, &Ty::Sampler, def.tok)?;
                    GlobalKind::Sampler {
                        binding: int_arg(a, 0)?,
                    }
                }
                "storage_texture" => {
                    let format = match a.args.get(1) {
                        Some(AttrArg::Ident(name)) => match name.as_str() {
                            "rgba8" => ImageFormat::Rgba8,
                            "rgba16f" => ImageFormat::Rgba16f,
                            "rgba32f" => ImageFormat::Rgba32f,
                            "r32f" => ImageFormat::R32f,
                            "r32u" => ImageFormat::R32u,
                            "rg32f" => ImageFormat::Rg32f,
                            _ => return error(a.tok, format!("unknown image format `{name}`")),
                        },
                        _ => return error(a.tok, "`storage_texture` needs a binding and a format"),
                    };
                    self.expect_type(&ty, &Ty::StorageTexture(ImageFormat::Rgba8), def.tok)?;
                    ty = Ty::StorageTexture(format);
                    GlobalKind::StorageTexture {
                        binding: int_arg(a, 0)?,
                        format,
                    }
                }
                "accel" => {
                    self.expect_type(&ty, &Ty::Accel, def.tok)?;
                    GlobalKind::Accel {
                        binding: int_arg(a, 0)?,
                    }
                }
                "payload" => {
                    self.check_payload_type(&ty, def.tok)?;
                    GlobalKind::Payload {
                        location: int_arg(a, 0)?,
                    }
                }
                "incoming_payload" => {
                    self.check_payload_type(&ty, def.tok)?;
                    GlobalKind::IncomingPayload {
                        location: int_arg(a, 0)?,
                    }
                }
                "hit_attribute" => {
                    self.check_payload_type(&ty, def.tok)?;
                    GlobalKind::HitAttribute
                }
                other => return error(a.tok, format!("unknown attribute `{other}` on a static")),
            };
            if let GlobalKind::Storage { binding, .. }
            | GlobalKind::Uniform { binding }
            | GlobalKind::Texture { binding }
            | GlobalKind::Sampler { binding }
            | GlobalKind::StorageTexture { binding, .. }
            | GlobalKind::Accel { binding } = kind
                && let Some(other) = bindings.insert(binding, def.name.clone())
            {
                return error(
                    def.tok,
                    format!(
                        "binding {binding} is used by both `{other}` and `{}`",
                        def.name
                    ),
                );
            }
            self.global_ids.insert(def.name.clone(), self.globals.len());
            self.globals.push(Global {
                name: def.name.clone(),
                ty,
                kind,
            });
        }
        Ok(())
    }

    fn expect_type(&self, got: &Ty, want: &Ty, tok: usize) -> Result<()> {
        if std::mem::discriminant(got) == std::mem::discriminant(want) {
            Ok(())
        } else {
            error(
                tok,
                format!(
                    "expected type `{}`, found `{}`",
                    self.ty_name(want),
                    self.ty_name(got)
                ),
            )
        }
    }

    fn check_payload_type(&self, ty: &Ty, tok: usize) -> Result<()> {
        if ty.is_opaque() || matches!(ty, Ty::RuntimeArray(_) | Ty::Bool) {
            return error(
                tok,
                "ray payloads and hit attributes need a plain sized type",
            );
        }
        Ok(())
    }

    fn check_buffer_type(&self, ty: &Ty, tok: usize) -> Result<()> {
        match ty {
            Ty::Bool => error(tok, "`bool` can't be stored in a buffer; use `u32`"),
            Ty::Void => error(tok, "a buffer needs a type"),
            t if t.is_opaque() => error(tok, "textures and samplers are not buffer contents"),
            Ty::Array(element, _) | Ty::RuntimeArray(element) => {
                self.check_buffer_type(element, tok)
            }
            Ty::Struct(id) => {
                for field in &self.structs[*id].fields {
                    self.check_buffer_type(&field.ty, tok)?;
                }
                Ok(())
            }
            _ => Ok(()),
        }
    }

    pub(crate) fn ty_name(&self, ty: &Ty) -> String {
        match ty {
            Ty::Void => "()".into(),
            Ty::Bool => "bool".into(),
            Ty::I32 => "i32".into(),
            Ty::U32 => "u32".into(),
            Ty::F32 => "f32".into(),
            Ty::Vec(Scalar::F32, n) => format!("vec{n}"),
            Ty::Vec(Scalar::I32, n) => format!("ivec{n}"),
            Ty::Vec(Scalar::U32, n) => format!("uvec{n}"),
            Ty::Mat(n) => format!("mat{n}"),
            Ty::Array(element, n) => format!("[{}; {n}]", self.ty_name(element)),
            Ty::RuntimeArray(element) => format!("[{}]", self.ty_name(element)),
            Ty::Struct(id) => self.structs[*id].name.clone(),
            Ty::Texture2D => "Texture2D".into(),
            Ty::Sampler => "Sampler".into(),
            Ty::StorageTexture(_) => "StorageTexture2D".into(),
            Ty::Accel => "Accel".into(),
            Ty::RayQuery => "RayQuery".into(),
        }
    }

    fn declare_signatures(&mut self, fns: &[&ast::FnDef]) -> Result<()> {
        for (id, def) in fns.iter().enumerate() {
            if self.fn_ids.contains_key(&def.name) || intrinsics::is_builtin_name(&def.name) {
                return error(def.tok, format!("`{}` is already defined", def.name));
            }
            let mut params = Vec::new();
            for param in &def.params {
                params.push(self.resolve_type(&param.ty, false)?);
            }
            let ret = match &def.ret {
                Some(ty) => self.resolve_type(ty, false)?,
                None => Ty::Void,
            };
            self.fn_ids.insert(def.name.clone(), id);
            self.sigs.push(Signature { params, ret });
        }
        Ok(())
    }

    fn entry_stage(&self, def: &ast::FnDef) -> Result<Option<(Stage, [u32; 3])>> {
        let mut found: Option<(Stage, [u32; 3])> = None;
        for a in &def.attrs {
            let stage = match a.name.as_str() {
                "compute" => Stage::Compute,
                "vertex" => Stage::Vertex,
                "fragment" => Stage::Fragment,
                "raygen" => Stage::RayGeneration,
                "miss" => Stage::Miss,
                "closest_hit" => Stage::ClosestHit,
                "any_hit" => Stage::AnyHit,
                "intersection" => Stage::Intersection,
                other => return error(a.tok, format!("unknown function attribute `{other}`")),
            };
            if found.is_some() {
                return error(a.tok, "a function is one entry point at most");
            }
            let mut size = [1, 1, 1];
            if stage == Stage::Compute {
                if a.args.is_empty() || a.args.len() > 3 {
                    return error(
                        a.tok,
                        "`compute` takes the workgroup size: `#[compute(x, y, z)]`",
                    );
                }
                for (i, slot) in size.iter_mut().enumerate().take(a.args.len()) {
                    *slot = int_arg(a, i)?;
                    if *slot == 0 {
                        return error(a.tok, "workgroup sizes are at least 1");
                    }
                }
            } else if !a.args.is_empty() {
                return error(a.tok, format!("`{}` takes no arguments", a.name));
            }
            found = Some((stage, size));
        }
        Ok(found)
    }

    fn check_fn(&mut self, id: FnId, def: &ast::FnDef) -> Result<(Function, FnCtx)> {
        let ret = self.sigs[id].ret.clone();
        let mut ctx = FnCtx::new(ret.clone());
        let entry_stage = self.entry_stage(def)?;
        let mut params = Vec::new();
        for (index, param) in def.params.iter().enumerate() {
            let ty = self.sigs[id].params[index].clone();
            if ctx.lookup(&param.name).is_some() {
                return error(
                    param.tok,
                    format!("parameter `{}` is declared twice", param.name),
                );
            }
            params.push(ctx.declare(&param.name, ty, false));
        }
        let entry = match entry_stage {
            Some((stage, workgroup_size)) => {
                Some(self.entry_info(def, stage, workgroup_size, &params, &ctx)?)
            }
            None => {
                for param in &def.params {
                    if !param.attrs.is_empty() {
                        return error(
                            param.attrs[0].tok,
                            "attributes on parameters are for entry points",
                        );
                    }
                }
                None
            }
        };
        let body = self.block(&mut ctx, &def.body, Some(&ret))?;
        if ret != Ty::Void && body.tail.is_none() && !block_returns(&body) {
            return error(
                def.body.tok,
                format!(
                    "`{}` must end with a `{}` value or a `return`",
                    def.name,
                    self.ty_name(&ret)
                ),
            );
        }
        let mut body = body;
        if let Some(tail) = body.tail.take() {
            let mut tail = *tail;
            self.coerce(&mut tail, &ret, def.body.tok)?;
            body.tail = Some(Box::new(tail));
        }
        Ok((
            Function {
                name: def.name.clone(),
                params,
                ret,
                locals: std::mem::take(&mut ctx.locals),
                body,
                entry,
            },
            ctx,
        ))
    }

    fn entry_info(
        &self,
        def: &ast::FnDef,
        stage: Stage,
        workgroup_size: [u32; 3],
        params: &[LocalId],
        ctx: &FnCtx,
    ) -> Result<EntryInfo> {
        let graphics = matches!(stage, Stage::Vertex | Stage::Fragment);
        if !graphics && (!def.params.is_empty() || def.ret.is_some()) {
            return error(
                def.tok,
                "this entry point takes no parameters and returns nothing",
            );
        }
        let mut entry_params = Vec::new();
        for (index, param) in def.params.iter().enumerate() {
            let ty = ctx.locals[params[index]].ty.clone();
            let vars = self.io_vars(&ty, &param.attrs, true, stage, param.tok)?;
            entry_params.push(EntryParam {
                local: params[index],
                vars,
            });
        }
        let outputs = match (&def.ret, graphics) {
            (Some(ret), true) => {
                let ty = self.resolve_type(ret, false)?;
                let bare = match stage {
                    Stage::Vertex => vec![IoBinding::Builtin(Builtin::Position)],
                    _ => vec![IoBinding::Location(0)],
                };
                if matches!(ty, Ty::Struct(_)) {
                    self.io_vars(&ty, &[], false, stage, def.tok)?
                } else {
                    if stage == Stage::Vertex && ty != Ty::Vec(Scalar::F32, 4) {
                        return error(
                            def.tok,
                            "a vertex shader returns a `vec4` position or a struct",
                        );
                    }
                    vec![IoVar {
                        path: Vec::new(),
                        ty,
                        binding: bare[0],
                    }]
                }
            }
            _ => Vec::new(),
        };
        if stage == Stage::Vertex
            && !outputs
                .iter()
                .any(|v| v.binding == IoBinding::Builtin(Builtin::Position))
        {
            return error(
                def.tok,
                "a vertex shader must output `#[builtin(position)]`",
            );
        }
        Ok(EntryInfo {
            stage,
            workgroup_size: if stage == Stage::Compute {
                workgroup_size
            } else {
                [0; 3]
            },
            params: entry_params,
            outputs,
        })
    }

    fn io_vars(
        &self,
        ty: &Ty,
        attrs: &[ast::Attr],
        input: bool,
        stage: Stage,
        tok: usize,
    ) -> Result<Vec<IoVar>> {
        let io_ok = |ty: &Ty| matches!(ty, Ty::F32 | Ty::I32 | Ty::U32 | Ty::Vec(..));
        if let Some(a) = attr(attrs, "location") {
            if !io_ok(ty) {
                return error(a.tok, "locations carry scalars and vectors");
            }
            return Ok(vec![IoVar {
                path: Vec::new(),
                ty: ty.clone(),
                binding: IoBinding::Location(int_arg(a, 0)?),
            }]);
        }
        let Ty::Struct(id) = ty else {
            return error(tok, "shader inputs need `#[location(n)]` or a struct type");
        };
        let mut vars = Vec::new();
        for (index, field) in self.structs[*id].fields.iter().enumerate() {
            let binding = match (field.location, field.builtin) {
                (Some(location), None) => IoBinding::Location(location),
                (None, Some(Builtin::Position)) if input && stage == Stage::Fragment => {
                    IoBinding::Builtin(Builtin::FragCoord)
                }
                (None, Some(Builtin::Position)) if !input && stage == Stage::Vertex => {
                    IoBinding::Builtin(Builtin::Position)
                }
                (None, Some(Builtin::FragDepth)) if !input && stage == Stage::Fragment => {
                    IoBinding::Builtin(Builtin::FragDepth)
                }
                _ => {
                    return error(
                        tok,
                        format!(
                            "field `{}` of `{}` needs a `#[location(n)]` or a builtin this stage allows",
                            field.name, self.structs[*id].name
                        ),
                    );
                }
            };
            if !io_ok(&field.ty) {
                return error(
                    tok,
                    format!("field `{}` can't be a shader input or output", field.name),
                );
            }
            vars.push(IoVar {
                path: vec![index as u32],
                ty: field.ty.clone(),
                binding,
            });
        }
        Ok(vars)
    }

    fn check_recursion(&self, ctxs: &[FnCtx], fns: &[&ast::FnDef]) -> Result<()> {
        fn visit(id: FnId, ctxs: &[FnCtx], state: &mut [u8], fns: &[&ast::FnDef]) -> Result<()> {
            match state[id] {
                2 => return Ok(()),
                1 => {
                    return error(
                        fns[id].tok,
                        format!("`{}` calls itself; shaders can't recurse", fns[id].name),
                    );
                }
                _ => {}
            }
            state[id] = 1;
            let mut calls: Vec<FnId> = ctxs[id].calls.iter().copied().collect();
            calls.sort_unstable();
            for callee in calls {
                visit(callee, ctxs, state, fns)?;
            }
            state[id] = 2;
            Ok(())
        }
        let mut state = vec![0u8; ctxs.len()];
        for id in 0..ctxs.len() {
            visit(id, ctxs, &mut state, fns)?;
        }
        Ok(())
    }

    fn check_stage_uses(
        &self,
        functions: &[Function],
        ctxs: &[FnCtx],
        fns: &[&ast::FnDef],
    ) -> Result<()> {
        for (id, function) in functions.iter().enumerate() {
            let Some(entry) = &function.entry else {
                continue;
            };
            let mut seen = HashSet::new();
            let mut stack = vec![id];
            while let Some(current) = stack.pop() {
                if !seen.insert(current) {
                    continue;
                }
                for (usage, tok) in &ctxs[current].uses {
                    if !self.stage_allows(entry.stage, usage) {
                        return error(
                            *tok,
                            format!(
                                "{} is not available in the {} entry point `{}`",
                                self.describe_use(usage),
                                entry.stage.rust_name(),
                                fns[id].name
                            ),
                        );
                    }
                }
                stack.extend(ctxs[current].calls.iter().copied());
            }
        }
        Ok(())
    }

    fn describe_use(&self, usage: &Use) -> String {
        match usage {
            Use::Builtin(b) => format!("`{}`", intrinsics::builtin_name(*b)),
            Use::Intrinsic(i) => format!("`{}`", intrinsics::intrinsic_name(*i)),
            Use::Global(id) => format!("`{}`", self.globals[*id].name),
            Use::Discard => "`discard`".into(),
            Use::ImplicitLod => "`sample` (use `sample_lod`)".into(),
        }
    }

    fn stage_allows(&self, stage: Stage, usage: &Use) -> bool {
        use Stage::*;
        match usage {
            Use::Discard | Use::ImplicitLod => stage == Fragment,
            Use::Builtin(b) => match b {
                Builtin::GlobalInvocationId
                | Builtin::LocalInvocationId
                | Builtin::WorkgroupId
                | Builtin::NumWorkgroups
                | Builtin::LocalInvocationIndex => stage == Compute,
                Builtin::VertexIndex | Builtin::InstanceIndex => stage == Vertex,
                Builtin::FrontFacing | Builtin::FragCoord => stage == Fragment,
                Builtin::LaunchId | Builtin::LaunchSize => stage.is_ray_tracing(),
                Builtin::WorldRayOrigin
                | Builtin::WorldRayDirection
                | Builtin::RayTMin
                | Builtin::RayTMax
                | Builtin::IncomingRayFlags => {
                    matches!(stage, Intersection | AnyHit | ClosestHit | Miss)
                }
                Builtin::ObjectRayOrigin | Builtin::ObjectRayDirection => {
                    matches!(stage, Intersection | AnyHit | ClosestHit)
                }
                Builtin::InstanceCustomIndex
                | Builtin::InstanceId
                | Builtin::PrimitiveId
                | Builtin::GeometryIndex
                | Builtin::HitKind => matches!(stage, Intersection | AnyHit | ClosestHit),
                Builtin::Position | Builtin::FragDepth => true,
            },
            Use::Intrinsic(i) => match i {
                Intrinsic::WorkgroupBarrier => stage == Compute,
                Intrinsic::TraceRay => matches!(stage, RayGeneration | ClosestHit | Miss),
                Intrinsic::ReportIntersection => stage == Intersection,
                Intrinsic::IgnoreIntersection | Intrinsic::TerminateRay => stage == AnyHit,
                _ => true,
            },
            Use::Global(_) => true,
        }
    }
}

pub(crate) fn block_returns(block: &Block) -> bool {
    match block.stmts.last() {
        Some(Stmt::Return(_)) => true,
        Some(Stmt::Loop(_)) => true,
        Some(Stmt::If(_, then, Some(otherwise))) => block_returns(then) && block_returns(otherwise),
        Some(Stmt::Expr(Expr {
            kind: ExprKind::If(_, then, otherwise),
            ..
        })) => block_returns(then) && block_returns(otherwise),
        _ => false,
    }
}

// ----- statements -----

impl Checker {
    fn block(&mut self, ctx: &mut FnCtx, block: &ast::Block, expect: Option<&Ty>) -> Result<Block> {
        ctx.scopes.push(Vec::new());
        let mut stmts = Vec::new();
        for stmt in &block.stmts {
            self.stmt(ctx, stmt, &mut stmts)?;
        }
        let tail = match &block.tail {
            Some(tail) => Some(Box::new(self.expr(ctx, tail, expect)?)),
            None => None,
        };
        ctx.scopes.pop();
        Ok(Block { stmts, tail })
    }

    fn stmt(&mut self, ctx: &mut FnCtx, stmt: &ast::Stmt, out: &mut Vec<Stmt>) -> Result<()> {
        match stmt {
            ast::Stmt::Let {
                name,
                mutable,
                ty,
                value,
                tok,
            } => {
                let declared = match ty {
                    Some(ty) => Some(self.resolve_type(ty, false)?),
                    None => None,
                };
                let mut value = self.expr(ctx, value, declared.as_ref())?;
                if let Some(declared) = &declared {
                    self.coerce(&mut value, declared, *tok)?;
                } else {
                    self.default_flexible(&mut value);
                }
                if value.ty == Ty::Void {
                    return error(*tok, "this expression has no value");
                }
                if value.ty.is_opaque() && value.ty != Ty::RayQuery {
                    return error(
                        *tok,
                        "textures, samplers and acceleration structures can't be stored in variables",
                    );
                }
                let id = ctx.declare(name, value.ty.clone(), *mutable);
                out.push(Stmt::Let(id, value));
            }
            ast::Stmt::Assign {
                target,
                op,
                value,
                tok,
            } => {
                let place = self.expr(ctx, target, None)?;
                self.check_assignable(ctx, &place, *tok)?;
                let mut value = match op {
                    Some(op) => {
                        let rhs = self.expr(ctx, value, Some(&place.ty))?;
                        self.binary(*op, place.clone(), rhs, *tok)?
                    }
                    None => self.expr(ctx, value, Some(&place.ty))?,
                };
                self.coerce(&mut value, &place.ty, *tok)?;
                out.push(Stmt::Assign(place, value));
            }
            ast::Stmt::Expr(expr) => match &expr.kind {
                ast::ExprKind::If(..) => {
                    let mut value = self.expr(ctx, expr, None)?;
                    if value.ty != Ty::Void {
                        return error(expr.tok, "an `if` statement with a value needs an `else`");
                    }
                    if let ExprKind::If(cond, then, otherwise) =
                        std::mem::replace(&mut value.kind, ExprKind::Bool(false))
                    {
                        out.push(Stmt::If(
                            *cond,
                            then,
                            Some(otherwise).filter(|b| !b.stmts.is_empty() || b.tail.is_some()),
                        ));
                    }
                }
                _ => {
                    let value = self.expr(ctx, expr, None)?;
                    out.push(Stmt::Expr(value));
                }
            },
            ast::Stmt::While { cond, body } => {
                let cond = self.condition(ctx, cond)?;
                ctx.loops += 1;
                let body = self.block(ctx, body, Some(&Ty::Void))?;
                ctx.loops -= 1;
                out.push(Stmt::While(cond, body));
            }
            ast::Stmt::Loop(body) => {
                ctx.loops += 1;
                let body = self.block(ctx, body, Some(&Ty::Void))?;
                ctx.loops -= 1;
                out.push(Stmt::Loop(body));
            }
            ast::Stmt::For {
                var,
                from,
                to,
                inclusive,
                body,
                tok,
            } => {
                let mut from = self.expr(ctx, from, None)?;
                let mut to = self.expr(ctx, to, None)?;
                if from.flexible && !to.flexible {
                    let ty = to.ty.clone();
                    self.coerce(&mut from, &ty, *tok)?;
                } else if to.flexible && !from.flexible {
                    let ty = from.ty.clone();
                    self.coerce(&mut to, &ty, *tok)?;
                }
                self.default_flexible(&mut from);
                self.default_flexible(&mut to);
                if from.ty != to.ty || !matches!(from.ty, Ty::I32 | Ty::U32) {
                    return error(*tok, "a `for` range needs two integers of the same type");
                }
                ctx.scopes.push(Vec::new());
                let var = ctx.declare(var, from.ty.clone(), false);
                ctx.loops += 1;
                let body = self.block(ctx, body, Some(&Ty::Void))?;
                ctx.loops -= 1;
                ctx.scopes.pop();
                out.push(Stmt::For {
                    var,
                    from,
                    to,
                    inclusive: *inclusive,
                    body,
                });
            }
            ast::Stmt::Break(tok) => {
                if ctx.loops == 0 {
                    return error(*tok, "`break` outside a loop");
                }
                out.push(Stmt::Break);
            }
            ast::Stmt::Continue(tok) => {
                if ctx.loops == 0 {
                    return error(*tok, "`continue` outside a loop");
                }
                out.push(Stmt::Continue);
            }
            ast::Stmt::Return(value, tok) => {
                let ret = ctx.ret.clone();
                match value {
                    Some(value) => {
                        let mut value = self.expr(ctx, value, Some(&ret))?;
                        if ret == Ty::Void {
                            return error(*tok, "this function returns nothing");
                        }
                        self.coerce(&mut value, &ret, *tok)?;
                        out.push(Stmt::Return(Some(value)));
                    }
                    None => {
                        if ret != Ty::Void {
                            return error(
                                *tok,
                                format!("expected a `{}` value", self.ty_name(&ret)),
                            );
                        }
                        out.push(Stmt::Return(None));
                    }
                }
            }
        }
        Ok(())
    }

    fn condition(&mut self, ctx: &mut FnCtx, cond: &ast::Expr) -> Result<Expr> {
        let cond_expr = self.expr(ctx, cond, Some(&Ty::Bool))?;
        if cond_expr.ty != Ty::Bool {
            return error(
                cond.tok,
                format!(
                    "a condition must be `bool`, found `{}`",
                    self.ty_name(&cond_expr.ty)
                ),
            );
        }
        Ok(cond_expr)
    }

    fn check_assignable(&self, ctx: &FnCtx, place: &Expr, tok: usize) -> Result<()> {
        match &place.kind {
            ExprKind::Local(id) => {
                if ctx.locals[*id].mutable {
                    Ok(())
                } else {
                    error(tok, format!("`{}` is not `mut`", ctx.locals[*id].name))
                }
            }
            ExprKind::Global(id) => {
                let global = &self.globals[*id];
                let writable = match global.kind {
                    GlobalKind::Storage { read_only, .. } => !read_only,
                    GlobalKind::Workgroup
                    | GlobalKind::Payload { .. }
                    | GlobalKind::IncomingPayload { .. }
                    | GlobalKind::HitAttribute => true,
                    _ => false,
                };
                if writable && !global.ty.is_opaque() {
                    Ok(())
                } else {
                    error(tok, format!("`{}` can't be assigned to", global.name))
                }
            }
            ExprKind::Field(base, _) | ExprKind::Index(base, _) => {
                self.check_assignable(ctx, base, tok)
            }
            ExprKind::Swizzle(base, lanes) if lanes.len() == 1 => {
                self.check_assignable(ctx, base, tok)
            }
            _ => error(
                tok,
                "the left side of `=` must be a variable, field or element",
            ),
        }
    }
}

// ----- expressions -----

impl Checker {
    pub(crate) fn default_flexible(&self, expr: &mut Expr) {
        expr.flexible = false;
    }

    /// Makes `expr` have type `ty`, retyping an untyped integer literal if that is what it takes.
    pub(crate) fn coerce(&self, expr: &mut Expr, ty: &Ty, tok: usize) -> Result<()> {
        if &expr.ty == ty {
            expr.flexible = false;
            return Ok(());
        }
        if expr.flexible {
            let value = literal_value(expr);
            match (value, ty) {
                (Some(v), Ty::U32) if v >= 0 => {
                    *expr = Expr {
                        kind: ExprKind::U32(v as u32),
                        ty: Ty::U32,
                        flexible: false,
                    };
                    return Ok(());
                }
                (Some(v), Ty::I32) => {
                    *expr = Expr {
                        kind: ExprKind::I32(v as i32),
                        ty: Ty::I32,
                        flexible: false,
                    };
                    return Ok(());
                }
                (Some(v), Ty::F32) => {
                    *expr = Expr {
                        kind: ExprKind::F32(v as f32),
                        ty: Ty::F32,
                        flexible: false,
                    };
                    return Ok(());
                }
                _ => {}
            }
        }
        error(
            tok,
            format!(
                "expected `{}`, found `{}`",
                self.ty_name(ty),
                self.ty_name(&expr.ty)
            ),
        )
    }

    pub(crate) fn expr(
        &mut self,
        ctx: &mut FnCtx,
        e: &ast::Expr,
        expect: Option<&Ty>,
    ) -> Result<Expr> {
        let tok = e.tok;
        match &e.kind {
            ast::ExprKind::Int(value, suffix) => match suffix.as_deref() {
                Some("u32") => Ok(plain(ExprKind::U32(*value as u32), Ty::U32)),
                Some(_) => Ok(plain(ExprKind::I32(*value as i32), Ty::I32)),
                None => {
                    let mut expr = plain(ExprKind::I32(*value as i32), Ty::I32);
                    expr.flexible = true;
                    if *value > i64::MAX as u64 {
                        return error(tok, "integer literal is too large");
                    }
                    Ok(expr)
                }
            },
            ast::ExprKind::Float(value) => Ok(plain(ExprKind::F32(*value as f32), Ty::F32)),
            ast::ExprKind::Bool(value) => Ok(plain(ExprKind::Bool(*value), Ty::Bool)),
            ast::ExprKind::Ident(name) => self.ident(ctx, name, tok),
            ast::ExprKind::Unary(op, operand) => {
                let operand = self.expr(ctx, operand, expect)?;
                self.unary(*op, operand, tok)
            }
            ast::ExprKind::Binary(op, lhs, rhs) => {
                let operand_expect = if matches!(op, ast::BinOp::And | ast::BinOp::Or) {
                    Some(Ty::Bool)
                } else {
                    None
                };
                let lhs = self.expr(ctx, lhs, operand_expect.as_ref())?;
                let rhs = self.expr(ctx, rhs, operand_expect.as_ref())?;
                self.binary(*op, lhs, rhs, tok)
            }
            ast::ExprKind::Call(name, args) => self.call(ctx, name, args, tok, expect),
            ast::ExprKind::Field(base, field) => {
                let base = self.expr(ctx, base, None)?;
                self.field(base, field, tok)
            }
            ast::ExprKind::Index(base, index) => {
                let base = self.expr(ctx, base, None)?;
                let mut index = self.expr(ctx, index, None)?;
                if index.flexible {
                    self.coerce(&mut index, &Ty::U32, tok)?;
                }
                if !matches!(index.ty, Ty::I32 | Ty::U32) {
                    return error(tok, "an index must be `i32` or `u32`");
                }
                let ty = match &base.ty {
                    Ty::Array(element, _) | Ty::RuntimeArray(element) => (**element).clone(),
                    Ty::Vec(scalar, _) => Ty::from_scalar(*scalar),
                    Ty::Mat(n) => Ty::Vec(Scalar::F32, *n),
                    other => {
                        return error(tok, format!("`{}` can't be indexed", self.ty_name(other)));
                    }
                };
                Ok(plain(ExprKind::Index(Box::new(base), Box::new(index)), ty))
            }
            ast::ExprKind::StructLit(name, fields) => self.struct_literal(ctx, name, fields, tok),
            ast::ExprKind::Cast(inner, ty) => {
                let inner = self.expr(ctx, inner, None)?;
                let ty = self.resolve_type(ty, false)?;
                self.cast(inner, ty, tok)
            }
            ast::ExprKind::If(cond, then, otherwise) => {
                let cond = self.condition(ctx, cond)?;
                let mut then = self.block(ctx, then, expect)?;
                let mut otherwise = match otherwise {
                    Some(e) => match &e.kind {
                        ast::ExprKind::Block(b) => self.block(ctx, b, expect)?,
                        _ => {
                            let inner = self.expr(ctx, e, expect)?;
                            Block {
                                stmts: Vec::new(),
                                tail: Some(Box::new(inner)),
                            }
                        }
                    },
                    None => Block {
                        stmts: Vec::new(),
                        tail: None,
                    },
                };
                let then_ty = then.tail.as_ref().map_or(Ty::Void, |t| t.ty.clone());
                let else_ty = otherwise.tail.as_ref().map_or(Ty::Void, |t| t.ty.clone());
                let ty = self.unify_branches(&mut then, &mut otherwise, then_ty, else_ty, tok)?;
                Ok(plain(ExprKind::If(Box::new(cond), then, otherwise), ty))
            }
            ast::ExprKind::Block(block) => {
                let block = self.block(ctx, block, expect)?;
                let ty = block.tail.as_ref().map_or(Ty::Void, |t| t.ty.clone());
                Ok(plain(ExprKind::Block(block), ty))
            }
        }
    }

    fn unify_branches(
        &self,
        then: &mut Block,
        otherwise: &mut Block,
        then_ty: Ty,
        else_ty: Ty,
        tok: usize,
    ) -> Result<Ty> {
        if then_ty == else_ty {
            for branch in [&mut *then, &mut *otherwise] {
                if let Some(tail) = &mut branch.tail {
                    tail.flexible = false;
                }
            }
            return Ok(then_ty);
        }
        if let (Some(a), Some(b)) = (&mut then.tail, &mut otherwise.tail) {
            if a.flexible && !b.flexible {
                self.coerce(a, &b.ty.clone(), tok)?;
                return Ok(b.ty.clone());
            }
            if b.flexible && !a.flexible {
                self.coerce(b, &a.ty.clone(), tok)?;
                return Ok(a.ty.clone());
            }
        }
        if block_returns(then) && else_ty != Ty::Void {
            return Ok(else_ty);
        }
        if block_returns(otherwise) && then_ty != Ty::Void {
            return Ok(then_ty);
        }
        error(
            tok,
            format!(
                "the branches of `if` have different types: `{}` and `{}`",
                self.ty_name(&then_ty),
                self.ty_name(&else_ty)
            ),
        )
    }

    fn ident(&mut self, ctx: &mut FnCtx, name: &str, tok: usize) -> Result<Expr> {
        if let Some(id) = ctx.lookup(name) {
            return Ok(plain(ExprKind::Local(id), ctx.locals[id].ty.clone()));
        }
        if let Some((ty, value)) = self.consts.get(name).cloned() {
            let mut expr = self.expr(ctx, &value, Some(&ty))?;
            self.coerce(&mut expr, &ty, tok)?;
            return Ok(expr);
        }
        if let Some(id) = self.global_ids.get(name).copied() {
            ctx.uses.push((Use::Global(id), tok));
            let global = &self.globals[id];
            return Ok(plain(ExprKind::Global(id), global.ty.clone()));
        }
        error(tok, format!("unknown name `{name}`"))
    }

    fn field(&mut self, base: Expr, field: &str, tok: usize) -> Result<Expr> {
        match &base.ty {
            Ty::Struct(id) => {
                let info = &self.structs[*id];
                match info.fields.iter().position(|f| f.name == field) {
                    Some(index) => {
                        let ty = info.fields[index].ty.clone();
                        Ok(plain(ExprKind::Field(Box::new(base), index as u32), ty))
                    }
                    None => error(tok, format!("`{}` has no field `{field}`", info.name)),
                }
            }
            Ty::Vec(scalar, n) => {
                let mut lanes = Vec::new();
                for c in field.chars() {
                    let lane = match c {
                        'x' | 'r' => 0,
                        'y' | 'g' => 1,
                        'z' | 'b' => 2,
                        'w' | 'a' => 3,
                        _ => return error(tok, format!("`{field}` is not a swizzle")),
                    };
                    if lane >= *n {
                        return error(
                            tok,
                            format!("`{}` has no component `{c}`", self.ty_name(&base.ty)),
                        );
                    }
                    lanes.push(lane);
                }
                if lanes.is_empty() || lanes.len() > 4 {
                    return error(tok, "a swizzle has 1 to 4 components");
                }
                let ty = if lanes.len() == 1 {
                    Ty::from_scalar(*scalar)
                } else {
                    Ty::Vec(*scalar, lanes.len() as u8)
                };
                Ok(plain(ExprKind::Swizzle(Box::new(base), lanes), ty))
            }
            other => error(
                tok,
                format!("`{}` has no field `{field}`", self.ty_name(other)),
            ),
        }
    }

    fn struct_literal(
        &mut self,
        ctx: &mut FnCtx,
        name: &str,
        fields: &[(String, ast::Expr)],
        tok: usize,
    ) -> Result<Expr> {
        let Some(id) = self.struct_ids.get(name).copied() else {
            return error(tok, format!("unknown struct `{name}`"));
        };
        let info = self.structs[id].clone();
        let mut parts: Vec<Option<Expr>> = vec![None; info.fields.len()];
        for (field, value) in fields {
            let Some(index) = info.fields.iter().position(|f| &f.name == field) else {
                return error(value.tok, format!("`{name}` has no field `{field}`"));
            };
            if parts[index].is_some() {
                return error(value.tok, format!("field `{field}` is set twice"));
            }
            let want = info.fields[index].ty.clone();
            let mut expr = self.expr(ctx, value, Some(&want))?;
            self.coerce(&mut expr, &want, value.tok)?;
            parts[index] = Some(expr);
        }
        let mut exprs = Vec::new();
        for (index, part) in parts.into_iter().enumerate() {
            match part {
                Some(part) => exprs.push(part),
                None => {
                    return error(
                        tok,
                        format!("field `{}` of `{name}` is missing", info.fields[index].name),
                    );
                }
            }
        }
        Ok(plain(ExprKind::Construct(exprs), Ty::Struct(id)))
    }

    fn unary(&self, op: ast::UnOp, operand: Expr, tok: usize) -> Result<Expr> {
        match op {
            ast::UnOp::Neg => {
                if operand.flexible
                    && let Some(v) = literal_value(&operand)
                {
                    let mut folded = plain(ExprKind::I32((-v) as i32), Ty::I32);
                    folded.flexible = true;
                    return Ok(folded);
                }
                match operand.ty.scalar() {
                    Some(Scalar::F32 | Scalar::I32) => {
                        let ty = operand.ty.clone();
                        Ok(plain(ExprKind::Unary(op, Box::new(operand)), ty))
                    }
                    _ => error(tok, format!("can't negate `{}`", self.ty_name(&operand.ty))),
                }
            }
            ast::UnOp::Not => {
                if operand.ty == Ty::Bool || operand.ty.is_int_like() {
                    let ty = operand.ty.clone();
                    let flexible = operand.flexible;
                    let mut out = plain(ExprKind::Unary(op, Box::new(operand)), ty);
                    out.flexible = flexible;
                    Ok(out)
                } else {
                    error(
                        tok,
                        format!("can't apply `!` to `{}`", self.ty_name(&operand.ty)),
                    )
                }
            }
        }
    }

    pub(crate) fn binary(
        &self,
        op: ast::BinOp,
        mut lhs: Expr,
        mut rhs: Expr,
        tok: usize,
    ) -> Result<Expr> {
        use ast::BinOp::*;
        if lhs.flexible && !rhs.flexible && rhs.ty.scalar().is_some() {
            let ty = Ty::from_scalar(rhs.ty.scalar().expect("checked"));
            self.coerce(&mut lhs, &ty, tok)?;
        } else if rhs.flexible && !lhs.flexible && lhs.ty.scalar().is_some() {
            let ty = Ty::from_scalar(lhs.ty.scalar().expect("checked"));
            self.coerce(&mut rhs, &ty, tok)?;
        }
        let both_flexible = lhs.flexible && rhs.flexible;
        let mismatch = |this: &Self| {
            error(
                tok,
                format!(
                    "can't apply this operator to `{}` and `{}`",
                    this.ty_name(&lhs.ty),
                    this.ty_name(&rhs.ty)
                ),
            )
        };
        match op {
            And | Or => {
                if lhs.ty != Ty::Bool || rhs.ty != Ty::Bool {
                    return mismatch(self);
                }
                Ok(plain(
                    ExprKind::Binary(op, Box::new(lhs), Box::new(rhs)),
                    Ty::Bool,
                ))
            }
            Eq | Ne | Lt | Le | Gt | Ge => {
                let comparable = lhs.ty == rhs.ty
                    && (lhs.ty.is_numeric_scalar()
                        || (lhs.ty == Ty::Bool && matches!(op, Eq | Ne)));
                if !comparable {
                    return mismatch(self);
                }
                lhs.flexible = false;
                rhs.flexible = false;
                Ok(plain(
                    ExprKind::Binary(op, Box::new(lhs), Box::new(rhs)),
                    Ty::Bool,
                ))
            }
            Shl | Shr => {
                if !lhs.ty.is_int_like()
                    || !rhs.ty.is_int_like()
                    || lhs.ty.is_vector() != rhs.ty.is_vector()
                {
                    return mismatch(self);
                }
                let ty = lhs.ty.clone();
                let mut out = plain(ExprKind::Binary(op, Box::new(lhs), Box::new(rhs)), ty);
                out.flexible = both_flexible;
                Ok(out)
            }
            BitAnd | BitOr | BitXor => {
                if lhs.ty != rhs.ty || !lhs.ty.is_int_like() {
                    return mismatch(self);
                }
                let ty = lhs.ty.clone();
                let mut out = plain(ExprKind::Binary(op, Box::new(lhs), Box::new(rhs)), ty);
                out.flexible = both_flexible;
                Ok(out)
            }
            Add | Sub | Mul | Div | Rem => self.arithmetic(op, lhs, rhs, tok, both_flexible),
        }
    }

    fn arithmetic(
        &self,
        op: ast::BinOp,
        lhs: Expr,
        rhs: Expr,
        tok: usize,
        both_flexible: bool,
    ) -> Result<Expr> {
        use ast::BinOp::*;
        let fail = |this: &Self| {
            error(
                tok,
                format!(
                    "can't apply this operator to `{}` and `{}`",
                    this.ty_name(&lhs.ty),
                    this.ty_name(&rhs.ty)
                ),
            )
        };
        let (lt, rt) = (lhs.ty.clone(), rhs.ty.clone());
        if let (Ty::Mat(n), other) | (other, Ty::Mat(n)) = (&lt, &rt)
            && op == Mul
            && (lt != rt || true)
        {
            let n = *n;
            let result = match (&lt, &rt) {
                (Ty::Mat(a), Ty::Mat(b)) if a == b => Ty::Mat(n),
                (Ty::Mat(a), Ty::Vec(Scalar::F32, b)) if a == b => Ty::Vec(Scalar::F32, n),
                (Ty::Vec(Scalar::F32, a), Ty::Mat(b)) if a == b => Ty::Vec(Scalar::F32, n),
                (Ty::Mat(_), Ty::F32) | (Ty::F32, Ty::Mat(_)) => Ty::Mat(n),
                _ => {
                    let _ = other;
                    return fail(self);
                }
            };
            return Ok(plain(
                ExprKind::Binary(op, Box::new(lhs), Box::new(rhs)),
                result,
            ));
        }
        if lt.scalar().is_none() || rt.scalar().is_none() || lt.scalar() != rt.scalar() {
            return fail(self);
        }
        let float = lt.is_float_like();
        if lt.is_vector() && rt.is_vector() {
            if lt != rt {
                return fail(self);
            }
            return Ok(plain(
                ExprKind::Binary(op, Box::new(lhs), Box::new(rhs)),
                lt,
            ));
        }
        if !lt.is_vector() && !rt.is_vector() {
            let mut out = plain(ExprKind::Binary(op, Box::new(lhs), Box::new(rhs)), lt);
            out.flexible = both_flexible;
            return Ok(out);
        }
        // One vector and one scalar.
        if op == Mul && float {
            let ty = if lt.is_vector() { lt } else { rt };
            return Ok(plain(
                ExprKind::Binary(op, Box::new(lhs), Box::new(rhs)),
                ty,
            ));
        }
        let (vector_ty, splat_lhs) = if lt.is_vector() {
            (lt, false)
        } else {
            (rt, true)
        };
        let n = vector_ty.components() as usize;
        let splat = |scalar: Expr| {
            plain(
                ExprKind::Construct(vec![scalar; 1]),
                Ty::Vec(vector_ty.scalar().expect("vector"), n as u8),
            )
        };
        let (lhs, rhs) = if splat_lhs {
            (splat(lhs), rhs)
        } else {
            (lhs, splat(rhs))
        };
        Ok(plain(
            ExprKind::Binary(op, Box::new(lhs), Box::new(rhs)),
            vector_ty,
        ))
    }

    fn cast(&self, inner: Expr, ty: Ty, tok: usize) -> Result<Expr> {
        if inner.ty == ty {
            return Ok(inner);
        }
        if inner.flexible {
            let mut inner = inner;
            if self.coerce(&mut inner, &ty, tok).is_ok() {
                return Ok(inner);
            }
            return error(
                tok,
                format!("can't cast an integer literal to `{}`", self.ty_name(&ty)),
            );
        }
        let ok = match (&inner.ty, &ty) {
            (a, b) if a.is_numeric_scalar() && b.is_numeric_scalar() => true,
            (Ty::Bool, Ty::U32 | Ty::I32) => true,
            (Ty::Vec(_, a), Ty::Vec(_, b)) => a == b,
            _ => false,
        };
        if !ok {
            return error(
                tok,
                format!(
                    "can't cast `{}` to `{}`",
                    self.ty_name(&inner.ty),
                    self.ty_name(&ty)
                ),
            );
        }
        Ok(plain(ExprKind::Cast(Box::new(inner)), ty))
    }

    fn call(
        &mut self,
        ctx: &mut FnCtx,
        name: &str,
        args: &[ast::Expr],
        tok: usize,
        expect: Option<&Ty>,
    ) -> Result<Expr> {
        if let Some(id) = self.fn_ids.get(name).copied() {
            let params = self.sigs[id].params.clone();
            let ret = self.sigs[id].ret.clone();
            if params.len() != args.len() {
                return error(
                    tok,
                    format!(
                        "`{name}` takes {} arguments, found {}",
                        params.len(),
                        args.len()
                    ),
                );
            }
            let mut checked = Vec::new();
            for (arg, want) in args.iter().zip(&params) {
                let mut value = self.expr(ctx, arg, Some(want))?;
                self.coerce(&mut value, want, arg.tok)?;
                checked.push(value);
            }
            ctx.calls.insert(id);
            return Ok(plain(ExprKind::Call(id, checked), ret));
        }
        intrinsics::call(self, ctx, name, args, tok, expect)
    }
}

pub(crate) fn plain(kind: ExprKind, ty: Ty) -> Expr {
    Expr {
        kind,
        ty,
        flexible: false,
    }
}

fn literal_value(expr: &Expr) -> Option<i64> {
    match expr.kind {
        ExprKind::I32(v) => Some(i64::from(v)),
        ExprKind::U32(v) => Some(i64::from(v)),
        _ => None,
    }
}
