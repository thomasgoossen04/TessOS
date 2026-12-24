//! The SPIR-V emitter: typed IR in, a SPIR-V 1.5 module for Vulkan 1.2+ out.
//!
//! Locals are `Function` variables with explicit loads and stores; drivers turn them into
//! registers. Buffer, uniform and push-constant data use explicit std430 layouts (`layout.rs`);
//! values copied between those and plain function-local types go through `OpCopyLogical`.
//! Control flow is structured: every `if` and loop declares its merge block, and statements after
//! a terminator open a fresh, unreachable block so emission never has to track dead code.

use std::collections::{BTreeSet, HashMap};

use super::ir::*;
use super::layout;
use super::spv::*;

type Id = u32;

#[derive(Clone)]
struct V {
    id: Id,
    ty: Ty,
}

#[derive(Clone)]
struct Place {
    ptr: Id,
    ty: Ty,
    laid: bool,
    class: u32,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum ReflectKind {
    StorageBuffer { read_only: bool },
    UniformBuffer,
    SampledTexture,
    Sampler,
    StorageTexture,
    AccelerationStructure,
}

#[derive(Debug)]
pub(crate) struct BindingReflect {
    pub binding: u32,
    pub name: String,
    pub kind: ReflectKind,
}

#[derive(Debug)]
pub(crate) struct EntryReflect {
    pub name: String,
    pub stage: Stage,
    pub workgroup_size: [u32; 3],
}

#[derive(Debug)]
pub(crate) struct Emitted {
    pub words: Vec<u32>,
    pub entries: Vec<EntryReflect>,
    pub bindings: Vec<BindingReflect>,
    pub push_size: u32,
}

struct GlobalVar {
    var: Id,
    /// Buffer-like globals are a block struct whose member 0 holds the data.
    block: bool,
}

#[derive(Default)]
struct FnState {
    body: Vec<u32>,
    vars: Vec<u32>,
    terminated: bool,
    locals: HashMap<LocalId, Id>,
    loops: Vec<(Id, Id)>,
    refs: BTreeSet<Id>,
    calls: BTreeSet<FnId>,
    outputs: Vec<(IoVar, Id)>,
    is_entry: bool,
}

struct Emitter<'a> {
    p: &'a Program,
    next_id: Id,
    caps: BTreeSet<u32>,
    exts: BTreeSet<&'static str>,
    glsl: Id,
    annotations: Vec<u32>,
    globals_section: Vec<u32>,
    functions: Vec<u32>,
    ty_cache: HashMap<(Ty, bool), Id>,
    ptr_cache: HashMap<(u32, Id), Id>,
    const_cache: HashMap<(Id, u32), Id>,
    fn_ty_cache: HashMap<Vec<Id>, Id>,
    sampled_cache: HashMap<Id, Id>,
    globals: Vec<GlobalVar>,
    builtin_vars: HashMap<Builtin, (Id, Ty)>,
    fn_ids: Vec<Id>,
    fn_refs: Vec<BTreeSet<Id>>,
    fn_calls: Vec<BTreeSet<FnId>>,
    entry_io: Vec<Vec<Id>>,
    f: FnState,
}

type R<T> = Result<T, String>;

pub(crate) fn emit(program: &Program) -> R<Emitted> {
    let mut e = Emitter {
        p: program,
        next_id: 1,
        caps: BTreeSet::from([CAP_SHADER, CAP_MATRIX]),
        exts: BTreeSet::new(),
        glsl: 0,
        annotations: Vec::new(),
        globals_section: Vec::new(),
        functions: Vec::new(),
        ty_cache: HashMap::new(),
        ptr_cache: HashMap::new(),
        const_cache: HashMap::new(),
        fn_ty_cache: HashMap::new(),
        sampled_cache: HashMap::new(),
        globals: Vec::new(),
        builtin_vars: HashMap::new(),
        fn_ids: Vec::new(),
        fn_refs: Vec::new(),
        fn_calls: Vec::new(),
        entry_io: Vec::new(),
        f: FnState::default(),
    };
    e.glsl = e.id();
    e.declare_globals()?;
    e.fn_ids = (0..program.functions.len()).map(|_| e.id()).collect();
    for index in 0..program.functions.len() {
        e.emit_function(index)?;
    }
    e.finish()
}

fn words_of_str(text: &str) -> Vec<u32> {
    let mut bytes = text.as_bytes().to_vec();
    bytes.push(0);
    while !bytes.len().is_multiple_of(4) {
        bytes.push(0);
    }
    bytes
        .chunks(4)
        .map(|c| u32::from_le_bytes([c[0], c[1], c[2], c[3]]))
        .collect()
}

fn push_inst(out: &mut Vec<u32>, op: u32, operands: &[u32]) {
    out.push(((operands.len() as u32 + 1) << 16) | op);
    out.extend_from_slice(operands);
}

fn has_aggregate(ty: &Ty) -> bool {
    matches!(ty, Ty::Struct(_) | Ty::Array(..) | Ty::RuntimeArray(_))
}

fn peel_arrays(ty: &Ty) -> &Ty {
    match ty {
        Ty::Array(element, _) | Ty::RuntimeArray(element) => peel_arrays(element),
        other => other,
    }
}

impl<'a> Emitter<'a> {
    fn id(&mut self) -> Id {
        let id = self.next_id;
        self.next_id += 1;
        id
    }

    // ----- module-level sections -----

    fn global_inst(&mut self, op: u32, operands: &[u32]) {
        push_inst(&mut self.globals_section, op, operands);
    }

    fn decorate(&mut self, target: Id, decoration: u32, args: &[u32]) {
        let mut operands = vec![target, decoration];
        operands.extend_from_slice(args);
        push_inst(&mut self.annotations, OP_DECORATE, &operands);
    }

    fn member_decorate(&mut self, target: Id, member: u32, decoration: u32, args: &[u32]) {
        let mut operands = vec![target, member, decoration];
        operands.extend_from_slice(args);
        push_inst(&mut self.annotations, OP_MEMBER_DECORATE, &operands);
    }

    fn type_with(&mut self, op: u32, operands: &[u32]) -> Id {
        let id = self.id();
        let mut all = vec![id];
        all.extend_from_slice(operands);
        self.global_inst(op, &all);
        id
    }

    fn spv_type(&mut self, ty: &Ty, laid: bool) -> Id {
        let laid = laid && has_aggregate(ty);
        if let Some(id) = self.ty_cache.get(&(ty.clone(), laid)) {
            return *id;
        }
        let id = match ty {
            Ty::Void => self.type_with(OP_TYPE_VOID, &[]),
            Ty::Bool => self.type_with(OP_TYPE_BOOL, &[]),
            Ty::I32 => self.type_with(OP_TYPE_INT, &[32, 1]),
            Ty::U32 => self.type_with(OP_TYPE_INT, &[32, 0]),
            Ty::F32 => self.type_with(OP_TYPE_FLOAT, &[32]),
            Ty::Vec(scalar, n) => {
                let component = self.spv_type(&Ty::from_scalar(*scalar), false);
                self.type_with(OP_TYPE_VECTOR, &[component, u32::from(*n)])
            }
            Ty::Mat(n) => {
                let column = self.spv_type(&Ty::Vec(Scalar::F32, *n), false);
                self.type_with(OP_TYPE_MATRIX, &[column, u32::from(*n)])
            }
            Ty::Array(element, count) => {
                let element_id = self.spv_type(element, laid);
                let count_id = self.const_u32(*count);
                let id = self.type_with(OP_TYPE_ARRAY, &[element_id, count_id]);
                if laid {
                    let stride = layout::array_stride(self.p, element);
                    self.decorate(id, DEC_ARRAY_STRIDE, &[stride]);
                }
                id
            }
            Ty::RuntimeArray(element) => {
                let element_id = self.spv_type(element, laid);
                let id = self.type_with(OP_TYPE_RUNTIME_ARRAY, &[element_id]);
                if laid {
                    let stride = layout::array_stride(self.p, element);
                    self.decorate(id, DEC_ARRAY_STRIDE, &[stride]);
                }
                id
            }
            Ty::Struct(sid) => {
                let fields: Vec<Ty> = self.p.structs[*sid]
                    .fields
                    .iter()
                    .map(|f| f.ty.clone())
                    .collect();
                let members: Vec<Id> = fields.iter().map(|f| self.spv_type(f, laid)).collect();
                let id = self.type_with(OP_TYPE_STRUCT, &members);
                if laid {
                    let offsets = layout::struct_layout(self.p, *sid).offsets;
                    for (i, field) in fields.iter().enumerate() {
                        self.member_decorate(id, i as u32, DEC_OFFSET, &[offsets[i]]);
                        self.decorate_matrix(id, i as u32, field);
                    }
                }
                id
            }
            Ty::Texture2D => {
                let float = self.spv_type(&Ty::F32, false);
                self.type_with(OP_TYPE_IMAGE, &[float, DIM_2D, 0, 0, 0, 1, IF_UNKNOWN])
            }
            Ty::StorageTexture(format) => {
                let (sampled, spv_format) = match format {
                    ImageFormat::Rgba8 => (Ty::F32, IF_RGBA8),
                    ImageFormat::Rgba16f => (Ty::F32, IF_RGBA16F),
                    ImageFormat::Rgba32f => (Ty::F32, IF_RGBA32F),
                    ImageFormat::R32f => (Ty::F32, IF_R32F),
                    ImageFormat::R32u => (Ty::U32, IF_R32UI),
                    ImageFormat::Rg32f => (Ty::F32, IF_RG32F),
                };
                if *format == ImageFormat::Rg32f {
                    self.caps.insert(CAP_STORAGE_IMAGE_EXTENDED_FORMATS);
                }
                let sampled_id = self.spv_type(&sampled, false);
                self.type_with(OP_TYPE_IMAGE, &[sampled_id, DIM_2D, 0, 0, 0, 2, spv_format])
            }
            Ty::Sampler => self.type_with(OP_TYPE_SAMPLER, &[]),
            Ty::Accel => self.type_with(OP_TYPE_ACCELERATION_STRUCTURE_KHR, &[]),
            Ty::RayQuery => self.type_with(OP_TYPE_RAY_QUERY_KHR, &[]),
        };
        self.ty_cache.insert((ty.clone(), laid), id);
        id
    }

    fn decorate_matrix(&mut self, strukt: Id, member: u32, ty: &Ty) {
        if let Ty::Mat(n) = peel_arrays(ty) {
            let (_, stride) = layout::matrix_column(*n);
            self.member_decorate(strukt, member, DEC_COL_MAJOR, &[]);
            self.member_decorate(strukt, member, DEC_MATRIX_STRIDE, &[stride]);
        }
    }

    fn pointer(&mut self, class: u32, pointee: Id) -> Id {
        if let Some(id) = self.ptr_cache.get(&(class, pointee)) {
            return *id;
        }
        let id = self.type_with(OP_TYPE_POINTER, &[class, pointee]);
        self.ptr_cache.insert((class, pointee), id);
        id
    }

    fn constant(&mut self, ty: &Ty, bits: u32) -> Id {
        let ty_id = self.spv_type(ty, false);
        if let Some(id) = self.const_cache.get(&(ty_id, bits)) {
            return *id;
        }
        let id = self.id();
        self.global_inst(OP_CONSTANT, &[ty_id, id, bits]);
        self.const_cache.insert((ty_id, bits), id);
        id
    }

    fn const_u32(&mut self, value: u32) -> Id {
        self.constant(&Ty::U32, value)
    }

    fn const_i32(&mut self, value: i32) -> Id {
        self.constant(&Ty::I32, value as u32)
    }

    fn const_f32(&mut self, value: f32) -> Id {
        self.constant(&Ty::F32, value.to_bits())
    }

    fn const_bool(&mut self, value: bool) -> Id {
        let ty = self.spv_type(&Ty::Bool, false);
        let key = (ty, u32::from(value));
        if let Some(id) = self.const_cache.get(&key) {
            return *id;
        }
        let id = self.id();
        let op = if value {
            OP_CONSTANT_TRUE
        } else {
            OP_CONSTANT_FALSE
        };
        self.global_inst(op, &[ty, id]);
        self.const_cache.insert(key, id);
        id
    }

    fn function_type(&mut self, ret: Id, params: &[Id]) -> Id {
        let mut key = vec![ret];
        key.extend_from_slice(params);
        if let Some(id) = self.fn_ty_cache.get(&key) {
            return *id;
        }
        let id = self.type_with(OP_TYPE_FUNCTION, &key);
        self.fn_ty_cache.insert(key, id);
        id
    }

    // ----- globals -----

    fn declare_globals(&mut self) -> R<()> {
        for index in 0..self.p.globals.len() {
            let global = self.p.globals[index].clone();
            let (class, block, laid_block) = match global.kind {
                GlobalKind::Storage { .. } => (SC_STORAGE_BUFFER, true, true),
                GlobalKind::Uniform { .. } => (SC_UNIFORM, true, true),
                GlobalKind::Push => (SC_PUSH_CONSTANT, true, true),
                GlobalKind::Workgroup => (SC_WORKGROUP, false, false),
                GlobalKind::Texture { .. }
                | GlobalKind::Sampler { .. }
                | GlobalKind::StorageTexture { .. }
                | GlobalKind::Accel { .. } => (SC_UNIFORM_CONSTANT, false, false),
                GlobalKind::Payload { .. } => (SC_RAY_PAYLOAD_KHR, false, false),
                GlobalKind::IncomingPayload { .. } => (SC_INCOMING_RAY_PAYLOAD_KHR, false, false),
                GlobalKind::HitAttribute => (SC_HIT_ATTRIBUTE_KHR, false, false),
            };
            let pointee = if block {
                let content = self.spv_type(&global.ty, laid_block);
                let strukt = self.type_with(OP_TYPE_STRUCT, &[content]);
                self.decorate(strukt, DEC_BLOCK, &[]);
                self.member_decorate(strukt, 0, DEC_OFFSET, &[0]);
                self.decorate_matrix(strukt, 0, &global.ty);
                if let GlobalKind::Storage {
                    read_only: true, ..
                } = global.kind
                {
                    self.member_decorate(strukt, 0, DEC_NON_WRITABLE, &[]);
                }
                strukt
            } else {
                self.spv_type(&global.ty, false)
            };
            if matches!(global.ty, Ty::Accel) {
                self.caps.insert(CAP_RAY_QUERY_KHR);
                self.exts.insert("SPV_KHR_ray_query");
            }
            let ptr = self.pointer(class, pointee);
            let var = self.id();
            self.global_inst(OP_VARIABLE, &[ptr, var, class]);
            match global.kind {
                GlobalKind::Storage { binding, .. }
                | GlobalKind::Uniform { binding }
                | GlobalKind::Texture { binding }
                | GlobalKind::Sampler { binding }
                | GlobalKind::StorageTexture { binding, .. }
                | GlobalKind::Accel { binding } => {
                    self.decorate(var, DEC_DESCRIPTOR_SET, &[0]);
                    self.decorate(var, DEC_BINDING, &[binding]);
                }
                GlobalKind::Payload { location } | GlobalKind::IncomingPayload { location } => {
                    self.decorate(var, DEC_LOCATION, &[location]);
                }
                _ => {}
            }
            self.globals.push(GlobalVar { var, block });
        }
        Ok(())
    }

    // ----- function bodies -----

    fn live(&mut self) {
        if self.f.terminated {
            let label = self.id();
            push_inst(&mut self.f.body, OP_LABEL, &[label]);
            self.f.terminated = false;
        }
    }

    fn op(&mut self, op: u32, operands: &[u32]) {
        self.live();
        push_inst(&mut self.f.body, op, operands);
    }

    fn op_res(&mut self, op: u32, ty: Id, operands: &[u32]) -> Id {
        self.live();
        let id = self.id();
        let mut all = vec![ty, id];
        all.extend_from_slice(operands);
        push_inst(&mut self.f.body, op, &all);
        id
    }

    fn terminate(&mut self, op: u32, operands: &[u32]) {
        self.live();
        push_inst(&mut self.f.body, op, operands);
        self.f.terminated = true;
    }

    fn label(&mut self, id: Id) {
        push_inst(&mut self.f.body, OP_LABEL, &[id]);
        self.f.terminated = false;
    }

    fn branch(&mut self, target: Id) {
        self.terminate(OP_BRANCH, &[target]);
    }

    fn note(&mut self, var: Id) {
        self.f.refs.insert(var);
    }

    fn local_var(&mut self, id: LocalId, ty: &Ty) -> Id {
        if let Some(var) = self.f.locals.get(&id) {
            return *var;
        }
        let var = self.new_var(ty);
        self.f.locals.insert(id, var);
        var
    }

    fn new_var(&mut self, ty: &Ty) -> Id {
        let plain = self.spv_type(ty, false);
        let ptr = self.pointer(SC_FUNCTION, plain);
        let var = self.id();
        push_inst(&mut self.f.vars, OP_VARIABLE, &[ptr, var, SC_FUNCTION]);
        var
    }

    fn emit_function(&mut self, index: usize) -> R<()> {
        let function = &self.p.functions[index];
        self.f = FnState {
            is_entry: function.entry.is_some(),
            ..FnState::default()
        };
        let fn_id = self.fn_ids[index];
        let ret_id = if function.entry.is_some() {
            self.spv_type(&Ty::Void, false)
        } else {
            self.spv_type(&function.ret, false)
        };
        let param_tys: Vec<Id> = if function.entry.is_some() {
            Vec::new()
        } else {
            function
                .params
                .iter()
                .map(|local| self.spv_type(&function.locals[*local].ty, false))
                .collect()
        };
        let fn_ty = self.function_type(ret_id, &param_tys);
        let entry_label = self.id();
        let param_ids: Vec<Id> = param_tys.iter().map(|_| self.id()).collect();

        let mut io_ids = Vec::new();
        if let Some(entry) = &function.entry {
            for param in &entry.params {
                let mut loaded = Vec::new();
                for var in &param.vars {
                    let id = self.io_var(var, true, entry.stage);
                    io_ids.push(id);
                    loaded.push((var.clone(), id));
                }
                self.init_entry_param(function, param.local, &loaded);
            }
            for var in &entry.outputs {
                let id = self.io_var(var, false, entry.stage);
                io_ids.push(id);
                self.f.outputs.push((var.clone(), id));
            }
        } else {
            for (local, id) in function.params.iter().zip(&param_ids) {
                let var = self.local_var(*local, &function.locals[*local].ty);
                self.op(OP_STORE, &[var, *id]);
            }
        }
        self.entry_io.push(io_ids);

        let tail = self.emit_block(&function.body)?;
        if !self.f.terminated {
            match (&function.entry, tail) {
                (Some(_), tail) => self.emit_return(tail),
                (None, Some(value)) => self.emit_return(Some(value)),
                (None, None) if function.ret == Ty::Void => self.emit_return(None),
                (None, None) => self.terminate(OP_UNREACHABLE, &[]),
            }
        }

        let mut out = Vec::new();
        push_inst(&mut out, OP_FUNCTION, &[ret_id, fn_id, 0, fn_ty]);
        for (ty, id) in param_tys.iter().zip(&param_ids) {
            push_inst(&mut out, OP_FUNCTION_PARAMETER, &[*ty, *id]);
        }
        push_inst(&mut out, OP_LABEL, &[entry_label]);
        out.extend_from_slice(&self.f.vars);
        out.extend_from_slice(&self.f.body);
        push_inst(&mut out, OP_FUNCTION_END, &[]);
        self.functions.extend(out);
        let state = std::mem::take(&mut self.f);
        self.fn_refs.push(state.refs);
        self.fn_calls.push(state.calls);
        Ok(())
    }

    fn init_entry_param(&mut self, function: &Function, local: LocalId, loaded: &[(IoVar, Id)]) {
        let ty = function.locals[local].ty.clone();
        let var = self.local_var(local, &ty);
        let mut values = Vec::new();
        for (io, id) in loaded {
            let value_ty = self.spv_type(&io.ty, false);
            let value = self.op_res(OP_LOAD, value_ty, &[*id]);
            values.push(value);
        }
        let value = if loaded.len() == 1 && loaded[0].0.path.is_empty() {
            values[0]
        } else {
            let struct_ty = self.spv_type(&ty, false);
            self.op_res(OP_COMPOSITE_CONSTRUCT, struct_ty, &values)
        };
        self.op(OP_STORE, &[var, value]);
    }

    fn io_var(&mut self, var: &IoVar, input: bool, stage: Stage) -> Id {
        let class = if input { SC_INPUT } else { SC_OUTPUT };
        let ty = self.spv_type(&var.ty, false);
        let ptr = self.pointer(class, ty);
        let id = self.id();
        self.global_inst(OP_VARIABLE, &[ptr, id, class]);
        match var.binding {
            IoBinding::Location(location) => {
                self.decorate(id, DEC_LOCATION, &[location]);
                let flat = var.ty.is_int_like()
                    && ((input && stage == Stage::Fragment) || (!input && stage == Stage::Vertex));
                if flat {
                    self.decorate(id, DEC_FLAT, &[]);
                }
            }
            IoBinding::Builtin(builtin) => {
                self.decorate(id, DEC_BUILT_IN, &[builtin_number(builtin)]);
            }
        }
        id
    }

    fn emit_return(&mut self, value: Option<V>) {
        if self.f.is_entry {
            let outputs = self.f.outputs.clone();
            for (io, var) in outputs {
                let Some(value) = &value else {
                    continue;
                };
                let part = if io.path.is_empty() {
                    value.id
                } else {
                    let ty = self.spv_type(&io.ty, false);
                    self.op_res(OP_COMPOSITE_EXTRACT, ty, &[value.id, io.path[0]])
                };
                self.op(OP_STORE, &[var, part]);
            }
            self.terminate(OP_RETURN, &[]);
        } else if let Some(value) = value {
            self.terminate(OP_RETURN_VALUE, &[value.id]);
        } else {
            self.terminate(OP_RETURN, &[]);
        }
    }

    fn emit_block(&mut self, block: &Block) -> R<Option<V>> {
        for stmt in &block.stmts {
            self.emit_stmt(stmt)?;
        }
        match &block.tail {
            Some(tail) => {
                let value = self.emit_expr(tail)?;
                Ok(Some(value))
            }
            None => Ok(None),
        }
    }

    fn emit_stmt(&mut self, stmt: &Stmt) -> R<()> {
        match stmt {
            Stmt::Let(local, expr) => {
                let var = self.local_var(*local, &expr.ty);
                if expr.ty != Ty::RayQuery {
                    let value = self.emit_expr(expr)?;
                    self.op(OP_STORE, &[var, value.id]);
                }
            }
            Stmt::Assign(target, value) => {
                let value = self.emit_expr(value)?;
                let place = self.emit_place(target)?;
                self.store(&place, &value);
            }
            Stmt::Expr(expr) => {
                self.emit_expr(expr)?;
            }
            Stmt::If(cond, then, otherwise) => {
                self.emit_if(cond, then, otherwise.as_ref(), None)?;
            }
            Stmt::While(cond, body) => self.emit_while(cond, body)?,
            Stmt::Loop(body) => self.emit_loop(body)?,
            Stmt::For {
                var,
                from,
                to,
                inclusive,
                body,
            } => self.emit_for(*var, from, to, *inclusive, body)?,
            Stmt::Break => {
                let (merge, _) = *self.f.loops.last().ok_or("break outside a loop")?;
                self.branch(merge);
            }
            Stmt::Continue => {
                let (_, cont) = *self.f.loops.last().ok_or("continue outside a loop")?;
                self.branch(cont);
            }
            Stmt::Return(value) => {
                let value = match value {
                    Some(expr) => Some(self.emit_expr(expr)?),
                    None => None,
                };
                self.emit_return(value);
            }
            Stmt::Discard => self.terminate(OP_KILL, &[]),
        }
        Ok(())
    }

    fn emit_if(
        &mut self,
        cond: &Expr,
        then: &Block,
        otherwise: Option<&Block>,
        result: Option<(Id, &Ty)>,
    ) -> R<()> {
        let cond = self.emit_expr(cond)?;
        let then_label = self.id();
        let else_label = if otherwise.is_some() { self.id() } else { 0 };
        let merge = self.id();
        self.op(OP_SELECTION_MERGE, &[merge, 0]);
        let false_target = if otherwise.is_some() {
            else_label
        } else {
            merge
        };
        self.terminate(OP_BRANCH_CONDITIONAL, &[cond.id, then_label, false_target]);
        for (label, block) in [(then_label, Some(then)), (else_label, otherwise)] {
            let Some(block) = block else {
                continue;
            };
            self.label(label);
            let tail = self.emit_block(block)?;
            if !self.f.terminated {
                if let (Some((var, _)), Some(tail)) = (result, tail) {
                    self.op(OP_STORE, &[var, tail.id]);
                }
                self.branch(merge);
            }
        }
        self.label(merge);
        Ok(())
    }

    fn emit_while(&mut self, cond: &Expr, body: &Block) -> R<()> {
        let (header, cond_label, body_label, cont, merge) =
            (self.id(), self.id(), self.id(), self.id(), self.id());
        self.branch(header);
        self.label(header);
        self.op(OP_LOOP_MERGE, &[merge, cont, 0]);
        self.branch(cond_label);
        self.label(cond_label);
        let cond = self.emit_expr(cond)?;
        self.terminate(OP_BRANCH_CONDITIONAL, &[cond.id, body_label, merge]);
        self.label(body_label);
        self.f.loops.push((merge, cont));
        self.emit_block(body)?;
        self.f.loops.pop();
        if !self.f.terminated {
            self.branch(cont);
        }
        self.label(cont);
        self.branch(header);
        self.label(merge);
        Ok(())
    }

    fn emit_loop(&mut self, body: &Block) -> R<()> {
        let (header, body_label, cont, merge) = (self.id(), self.id(), self.id(), self.id());
        self.branch(header);
        self.label(header);
        self.op(OP_LOOP_MERGE, &[merge, cont, 0]);
        self.branch(body_label);
        self.label(body_label);
        self.f.loops.push((merge, cont));
        self.emit_block(body)?;
        self.f.loops.pop();
        if !self.f.terminated {
            self.branch(cont);
        }
        self.label(cont);
        self.branch(header);
        self.label(merge);
        Ok(())
    }

    fn emit_for(
        &mut self,
        var: LocalId,
        from: &Expr,
        to: &Expr,
        inclusive: bool,
        body: &Block,
    ) -> R<()> {
        let ty = from.ty.clone();
        let counter = self.local_var(var, &ty);
        let start = self.emit_expr(from)?;
        let end = self.emit_expr(to)?;
        self.op(OP_STORE, &[counter, start.id]);
        let (header, cond_label, body_label, cont, merge) =
            (self.id(), self.id(), self.id(), self.id(), self.id());
        self.branch(header);
        self.label(header);
        self.op(OP_LOOP_MERGE, &[merge, cont, 0]);
        self.branch(cond_label);
        self.label(cond_label);
        let ty_id = self.spv_type(&ty, false);
        let current = self.op_res(OP_LOAD, ty_id, &[counter]);
        let signed = ty == Ty::I32;
        let op = match (signed, inclusive) {
            (true, false) => OP_S_LESS_THAN,
            (true, true) => OP_S_LESS_THAN_EQUAL,
            (false, false) => OP_U_LESS_THAN,
            (false, true) => OP_U_LESS_THAN_EQUAL,
        };
        let bool_ty = self.spv_type(&Ty::Bool, false);
        let in_range = self.op_res(op, bool_ty, &[current, end.id]);
        self.terminate(OP_BRANCH_CONDITIONAL, &[in_range, body_label, merge]);
        self.label(body_label);
        self.f.loops.push((merge, cont));
        self.emit_block(body)?;
        self.f.loops.pop();
        if !self.f.terminated {
            self.branch(cont);
        }
        self.label(cont);
        let current = self.op_res(OP_LOAD, ty_id, &[counter]);
        let one = if signed {
            self.const_i32(1)
        } else {
            self.const_u32(1)
        };
        let next = self.op_res(OP_I_ADD, ty_id, &[current, one]);
        self.op(OP_STORE, &[counter, next]);
        self.branch(header);
        self.label(merge);
        Ok(())
    }

    // ----- places -----

    fn is_place(expr: &Expr) -> bool {
        match &expr.kind {
            ExprKind::Local(_) => true,
            ExprKind::Global(_) => !expr.ty.is_opaque(),
            ExprKind::Field(base, _) | ExprKind::Index(base, _) => Self::is_place(base),
            ExprKind::Swizzle(base, lanes) => lanes.len() == 1 && Self::is_place(base),
            _ => false,
        }
    }

    fn emit_place(&mut self, expr: &Expr) -> R<Place> {
        match &expr.kind {
            ExprKind::Local(id) => {
                let var = self.local_var(*id, &expr.ty);
                Ok(Place {
                    ptr: var,
                    ty: expr.ty.clone(),
                    laid: false,
                    class: SC_FUNCTION,
                })
            }
            ExprKind::Global(id) => {
                let global = &self.p.globals[*id];
                let GlobalVar { var, block } = {
                    let g = &self.globals[*id];
                    GlobalVar {
                        var: g.var,
                        block: g.block,
                    }
                };
                self.note(var);
                if block {
                    let class = match global.kind {
                        GlobalKind::Storage { .. } => SC_STORAGE_BUFFER,
                        GlobalKind::Uniform { .. } => SC_UNIFORM,
                        _ => SC_PUSH_CONSTANT,
                    };
                    let pointee = self.spv_type(&global.ty.clone(), true);
                    let ptr_ty = self.pointer(class, pointee);
                    let zero = self.const_u32(0);
                    let ptr = self.op_res(OP_ACCESS_CHAIN, ptr_ty, &[var, zero]);
                    Ok(Place {
                        ptr,
                        ty: expr.ty.clone(),
                        laid: true,
                        class,
                    })
                } else {
                    let class = match global.kind {
                        GlobalKind::Workgroup => SC_WORKGROUP,
                        GlobalKind::Payload { .. } => SC_RAY_PAYLOAD_KHR,
                        GlobalKind::IncomingPayload { .. } => SC_INCOMING_RAY_PAYLOAD_KHR,
                        GlobalKind::HitAttribute => SC_HIT_ATTRIBUTE_KHR,
                        _ => SC_UNIFORM_CONSTANT,
                    };
                    Ok(Place {
                        ptr: var,
                        ty: expr.ty.clone(),
                        laid: false,
                        class,
                    })
                }
            }
            ExprKind::Field(base, index) => {
                let base_place = self.place_or_spill(base)?;
                let index_id = self.const_u32(*index);
                self.chain(&base_place, index_id, expr.ty.clone())
            }
            ExprKind::Index(base, index) => {
                let base_place = self.place_or_spill(base)?;
                let index = self.emit_expr(index)?;
                self.chain(&base_place, index.id, expr.ty.clone())
            }
            ExprKind::Swizzle(base, lanes) if lanes.len() == 1 => {
                let base_place = self.place_or_spill(base)?;
                let index_id = self.const_u32(u32::from(lanes[0]));
                self.chain(&base_place, index_id, expr.ty.clone())
            }
            _ => {
                let value = self.emit_expr(expr)?;
                Ok(self.spill(&value))
            }
        }
    }

    fn chain(&mut self, base: &Place, index: Id, ty: Ty) -> R<Place> {
        let pointee = self.spv_type(&ty, base.laid);
        let ptr_ty = self.pointer(base.class, pointee);
        let ptr = self.op_res(OP_ACCESS_CHAIN, ptr_ty, &[base.ptr, index]);
        Ok(Place {
            ptr,
            ty,
            laid: base.laid,
            class: base.class,
        })
    }

    fn place_or_spill(&mut self, expr: &Expr) -> R<Place> {
        if Self::is_place(expr) {
            self.emit_place(expr)
        } else {
            let value = self.emit_expr(expr)?;
            Ok(self.spill(&value))
        }
    }

    fn spill(&mut self, value: &V) -> Place {
        let var = self.new_var(&value.ty);
        self.op(OP_STORE, &[var, value.id]);
        Place {
            ptr: var,
            ty: value.ty.clone(),
            laid: false,
            class: SC_FUNCTION,
        }
    }

    fn load(&mut self, place: &Place) -> V {
        let plain = self.spv_type(&place.ty, false);
        if place.laid && has_aggregate(&place.ty) {
            let laid = self.spv_type(&place.ty, true);
            let raw = self.op_res(OP_LOAD, laid, &[place.ptr]);
            let id = self.op_res(OP_COPY_LOGICAL, plain, &[raw]);
            V {
                id,
                ty: place.ty.clone(),
            }
        } else {
            let id = self.op_res(OP_LOAD, plain, &[place.ptr]);
            V {
                id,
                ty: place.ty.clone(),
            }
        }
    }

    fn store(&mut self, place: &Place, value: &V) {
        if place.laid && has_aggregate(&place.ty) {
            let laid = self.spv_type(&place.ty, true);
            let converted = self.op_res(OP_COPY_LOGICAL, laid, &[value.id]);
            self.op(OP_STORE, &[place.ptr, converted]);
        } else {
            self.op(OP_STORE, &[place.ptr, value.id]);
        }
    }
}

// ----- expressions -----

impl Emitter<'_> {
    fn emit_expr(&mut self, expr: &Expr) -> R<V> {
        let ty = expr.ty.clone();
        match &expr.kind {
            ExprKind::Bool(v) => Ok(V {
                id: self.const_bool(*v),
                ty,
            }),
            ExprKind::I32(v) => Ok(V {
                id: self.const_i32(*v),
                ty,
            }),
            ExprKind::U32(v) => Ok(V {
                id: self.const_u32(*v),
                ty,
            }),
            ExprKind::F32(v) => Ok(V {
                id: self.const_f32(*v),
                ty,
            }),
            ExprKind::Local(_) | ExprKind::Global(_) => {
                if ty.is_opaque() {
                    return self.load_opaque(expr);
                }
                let place = self.emit_place(expr)?;
                Ok(self.load(&place))
            }
            ExprKind::Field(base, index) => {
                if Self::is_place(expr) {
                    let place = self.emit_place(expr)?;
                    return Ok(self.load(&place));
                }
                let base = self.emit_expr(base)?;
                let ty_id = self.spv_type(&ty, false);
                let id = self.op_res(OP_COMPOSITE_EXTRACT, ty_id, &[base.id, *index]);
                Ok(V { id, ty })
            }
            ExprKind::Index(base, index) => {
                if Self::is_place(expr) {
                    let place = self.emit_place(expr)?;
                    return Ok(self.load(&place));
                }
                if matches!(base.ty, Ty::Vec(..)) {
                    let base = self.emit_expr(base)?;
                    let index = self.emit_expr(index)?;
                    let ty_id = self.spv_type(&ty, false);
                    let id = self.op_res(OP_VECTOR_EXTRACT_DYNAMIC, ty_id, &[base.id, index.id]);
                    return Ok(V { id, ty });
                }
                let place = self.emit_place(expr)?;
                Ok(self.load(&place))
            }
            ExprKind::Swizzle(base, lanes) => {
                if lanes.len() == 1 && Self::is_place(expr) {
                    let place = self.emit_place(expr)?;
                    return Ok(self.load(&place));
                }
                let base = self.emit_expr(base)?;
                let ty_id = self.spv_type(&ty, false);
                if lanes.len() == 1 {
                    let id =
                        self.op_res(OP_COMPOSITE_EXTRACT, ty_id, &[base.id, u32::from(lanes[0])]);
                    return Ok(V { id, ty });
                }
                let mut operands = vec![base.id, base.id];
                operands.extend(lanes.iter().map(|l| u32::from(*l)));
                let id = self.op_res(OP_VECTOR_SHUFFLE, ty_id, &operands);
                Ok(V { id, ty })
            }
            ExprKind::Unary(op, operand) => {
                let value = self.emit_expr(operand)?;
                let ty_id = self.spv_type(&ty, false);
                let code = match (op, ty.scalar(), &ty) {
                    (UnOp::Neg, Some(Scalar::F32), _) => OP_F_NEGATE,
                    (UnOp::Neg, _, _) => OP_S_NEGATE,
                    (UnOp::Not, _, Ty::Bool) => OP_LOGICAL_NOT,
                    (UnOp::Not, _, _) => OP_NOT,
                };
                let id = self.op_res(code, ty_id, &[value.id]);
                Ok(V { id, ty })
            }
            ExprKind::Binary(op, lhs, rhs) => self.emit_binary(*op, lhs, rhs, ty),
            ExprKind::Construct(parts) => self.emit_construct(parts, ty),
            ExprKind::Cast(inner) => self.emit_cast(inner, ty),
            ExprKind::Call(fn_index, args) => {
                let mut ids = Vec::new();
                for arg in args {
                    ids.push(self.emit_expr(arg)?.id);
                }
                self.f.calls.insert(*fn_index);
                let ret = self.spv_type(&ty, false);
                let mut operands = vec![self.fn_ids[*fn_index]];
                operands.extend(ids);
                let id = self.op_res(OP_FUNCTION_CALL, ret, &operands);
                Ok(V { id, ty })
            }
            ExprKind::Intrinsic(intrinsic, args) => self.emit_intrinsic(*intrinsic, args, ty),
            ExprKind::If(cond, then, otherwise) => {
                if ty == Ty::Void {
                    self.emit_if(cond, then, Some(otherwise), None)?;
                    return Ok(V { id: 0, ty });
                }
                let var = self.new_var(&ty);
                self.emit_if(cond, then, Some(otherwise), Some((var, &ty)))?;
                let ty_id = self.spv_type(&ty, false);
                let id = self.op_res(OP_LOAD, ty_id, &[var]);
                Ok(V { id, ty })
            }
            ExprKind::Block(block) => match self.emit_block(block)? {
                Some(value) => Ok(value),
                None => Ok(V {
                    id: 0,
                    ty: Ty::Void,
                }),
            },
        }
    }

    fn load_opaque(&mut self, expr: &Expr) -> R<V> {
        let ExprKind::Global(id) = &expr.kind else {
            return Err("an opaque value is not a global".into());
        };
        let var = self.globals[*id].var;
        self.note(var);
        let ty_id = self.spv_type(&expr.ty, false);
        let value = self.op_res(OP_LOAD, ty_id, &[var]);
        Ok(V {
            id: value,
            ty: expr.ty.clone(),
        })
    }

    fn emit_binary(&mut self, op: BinOp, lhs: &Expr, rhs: &Expr, ty: Ty) -> R<V> {
        if matches!(op, BinOp::And | BinOp::Or) {
            return self.emit_short_circuit(op, lhs, rhs);
        }
        let a = self.emit_expr(lhs)?;
        let b = self.emit_expr(rhs)?;
        let ty_id = self.spv_type(&ty, false);
        let operand_scalar = a.ty.scalar();
        let float = operand_scalar == Some(Scalar::F32);
        let signed = operand_scalar == Some(Scalar::I32);
        let id = match op {
            BinOp::Add => self.op_res(
                if float { OP_F_ADD } else { OP_I_ADD },
                ty_id,
                &[a.id, b.id],
            ),
            BinOp::Sub => self.op_res(
                if float { OP_F_SUB } else { OP_I_SUB },
                ty_id,
                &[a.id, b.id],
            ),
            BinOp::Mul => match (&a.ty, &b.ty) {
                (Ty::Mat(_), Ty::Mat(_)) => {
                    self.op_res(OP_MATRIX_TIMES_MATRIX, ty_id, &[a.id, b.id])
                }
                (Ty::Mat(_), Ty::Vec(..)) => {
                    self.op_res(OP_MATRIX_TIMES_VECTOR, ty_id, &[a.id, b.id])
                }
                (Ty::Vec(..), Ty::Mat(_)) => {
                    self.op_res(OP_VECTOR_TIMES_MATRIX, ty_id, &[a.id, b.id])
                }
                (Ty::Mat(_), Ty::F32) => self.op_res(OP_MATRIX_TIMES_SCALAR, ty_id, &[a.id, b.id]),
                (Ty::F32, Ty::Mat(_)) => self.op_res(OP_MATRIX_TIMES_SCALAR, ty_id, &[b.id, a.id]),
                (Ty::Vec(..), Ty::F32) => self.op_res(OP_VECTOR_TIMES_SCALAR, ty_id, &[a.id, b.id]),
                (Ty::F32, Ty::Vec(..)) => self.op_res(OP_VECTOR_TIMES_SCALAR, ty_id, &[b.id, a.id]),
                _ => self.op_res(
                    if float { OP_F_MUL } else { OP_I_MUL },
                    ty_id,
                    &[a.id, b.id],
                ),
            },
            BinOp::Div => {
                let code = if float {
                    OP_F_DIV
                } else if signed {
                    OP_S_DIV
                } else {
                    OP_U_DIV
                };
                self.op_res(code, ty_id, &[a.id, b.id])
            }
            BinOp::Rem => {
                if float {
                    self.op_res(OP_F_REM, ty_id, &[a.id, b.id])
                } else if signed {
                    let quotient = self.op_res(OP_S_DIV, ty_id, &[a.id, b.id]);
                    let product = self.op_res(OP_I_MUL, ty_id, &[quotient, b.id]);
                    self.op_res(OP_I_SUB, ty_id, &[a.id, product])
                } else {
                    self.op_res(OP_U_MOD, ty_id, &[a.id, b.id])
                }
            }
            BinOp::BitAnd => self.op_res(OP_BITWISE_AND, ty_id, &[a.id, b.id]),
            BinOp::BitOr => self.op_res(OP_BITWISE_OR, ty_id, &[a.id, b.id]),
            BinOp::BitXor => self.op_res(OP_BITWISE_XOR, ty_id, &[a.id, b.id]),
            BinOp::Shl => self.op_res(OP_SHIFT_LEFT_LOGICAL, ty_id, &[a.id, b.id]),
            BinOp::Shr => {
                let code = if signed {
                    OP_SHIFT_RIGHT_ARITHMETIC
                } else {
                    OP_SHIFT_RIGHT_LOGICAL
                };
                self.op_res(code, ty_id, &[a.id, b.id])
            }
            BinOp::Eq | BinOp::Ne | BinOp::Lt | BinOp::Le | BinOp::Gt | BinOp::Ge => {
                let code = compare_op(op, &a.ty);
                self.op_res(code, ty_id, &[a.id, b.id])
            }
            BinOp::And | BinOp::Or => unreachable!("handled above"),
        };
        Ok(V { id, ty })
    }

    fn emit_short_circuit(&mut self, op: BinOp, lhs: &Expr, rhs: &Expr) -> R<V> {
        let result = self.new_var(&Ty::Bool);
        let a = self.emit_expr(lhs)?;
        self.op(OP_STORE, &[result, a.id]);
        let (rhs_label, merge) = (self.id(), self.id());
        self.op(OP_SELECTION_MERGE, &[merge, 0]);
        if op == BinOp::And {
            self.terminate(OP_BRANCH_CONDITIONAL, &[a.id, rhs_label, merge]);
        } else {
            self.terminate(OP_BRANCH_CONDITIONAL, &[a.id, merge, rhs_label]);
        }
        self.label(rhs_label);
        let b = self.emit_expr(rhs)?;
        self.op(OP_STORE, &[result, b.id]);
        self.branch(merge);
        self.label(merge);
        let bool_ty = self.spv_type(&Ty::Bool, false);
        let id = self.op_res(OP_LOAD, bool_ty, &[result]);
        Ok(V { id, ty: Ty::Bool })
    }

    fn emit_construct(&mut self, parts: &[Expr], ty: Ty) -> R<V> {
        if ty == Ty::RayQuery {
            return Err("a ray query is created by `let`".into());
        }
        let mut ids = Vec::new();
        for part in parts {
            ids.push(self.emit_expr(part)?.id);
        }
        if let Ty::Vec(_, n) = &ty
            && ids.len() == 1
            && parts[0].ty.components() == 1
            && *n > 1
        {
            ids = vec![ids[0]; usize::from(*n)];
        }
        let ty_id = self.spv_type(&ty, false);
        let id = self.op_res(OP_COMPOSITE_CONSTRUCT, ty_id, &ids);
        Ok(V { id, ty })
    }

    fn emit_cast(&mut self, inner: &Expr, ty: Ty) -> R<V> {
        let value = self.emit_expr(inner)?;
        let ty_id = self.spv_type(&ty, false);
        let from = value.ty.scalar();
        let to = ty.scalar();
        let id = match (from, to) {
            (Some(Scalar::F32), Some(Scalar::I32)) => {
                self.op_res(OP_CONVERT_F_TO_S, ty_id, &[value.id])
            }
            (Some(Scalar::F32), Some(Scalar::U32)) => {
                self.op_res(OP_CONVERT_F_TO_U, ty_id, &[value.id])
            }
            (Some(Scalar::I32), Some(Scalar::F32)) => {
                self.op_res(OP_CONVERT_S_TO_F, ty_id, &[value.id])
            }
            (Some(Scalar::U32), Some(Scalar::F32)) => {
                self.op_res(OP_CONVERT_U_TO_F, ty_id, &[value.id])
            }
            (Some(Scalar::I32), Some(Scalar::U32)) | (Some(Scalar::U32), Some(Scalar::I32)) => {
                self.op_res(OP_BITCAST, ty_id, &[value.id])
            }
            (None, Some(scalar)) if value.ty == Ty::Bool => {
                let (one, zero) = if scalar == Scalar::I32 {
                    (self.const_i32(1), self.const_i32(0))
                } else {
                    (self.const_u32(1), self.const_u32(0))
                };
                self.op_res(OP_SELECT, ty_id, &[value.id, one, zero])
            }
            _ => value.id,
        };
        Ok(V { id, ty })
    }
}

fn compare_op(op: BinOp, operand: &Ty) -> u32 {
    let table = match operand {
        Ty::F32 => [
            OP_F_ORD_EQUAL,
            OP_F_UNORD_NOT_EQUAL,
            OP_F_ORD_LESS_THAN,
            OP_F_ORD_LESS_THAN_EQUAL,
            OP_F_ORD_GREATER_THAN,
            OP_F_ORD_GREATER_THAN_EQUAL,
        ],
        Ty::I32 => [
            OP_I_EQUAL,
            OP_I_NOT_EQUAL,
            OP_S_LESS_THAN,
            OP_S_LESS_THAN_EQUAL,
            OP_S_GREATER_THAN,
            OP_S_GREATER_THAN_EQUAL,
        ],
        Ty::Bool => [OP_LOGICAL_EQUAL, OP_LOGICAL_NOT_EQUAL, 0, 0, 0, 0],
        _ => [
            OP_I_EQUAL,
            OP_I_NOT_EQUAL,
            OP_U_LESS_THAN,
            OP_U_LESS_THAN_EQUAL,
            OP_U_GREATER_THAN,
            OP_U_GREATER_THAN_EQUAL,
        ],
    };
    match op {
        BinOp::Eq => table[0],
        BinOp::Ne => table[1],
        BinOp::Lt => table[2],
        BinOp::Le => table[3],
        BinOp::Gt => table[4],
        _ => table[5],
    }
}

fn builtin_number(builtin: Builtin) -> u32 {
    match builtin {
        Builtin::Position => BI_POSITION,
        Builtin::FragDepth => BI_FRAG_DEPTH,
        Builtin::FragCoord => BI_FRAG_COORD,
        Builtin::GlobalInvocationId => BI_GLOBAL_INVOCATION_ID,
        Builtin::LocalInvocationId => BI_LOCAL_INVOCATION_ID,
        Builtin::WorkgroupId => BI_WORKGROUP_ID,
        Builtin::NumWorkgroups => BI_NUM_WORKGROUPS,
        Builtin::LocalInvocationIndex => BI_LOCAL_INVOCATION_INDEX,
        Builtin::VertexIndex => BI_VERTEX_INDEX,
        Builtin::InstanceIndex => BI_INSTANCE_INDEX,
        Builtin::FrontFacing => BI_FRONT_FACING,
        Builtin::LaunchId => BI_LAUNCH_ID_KHR,
        Builtin::LaunchSize => BI_LAUNCH_SIZE_KHR,
        Builtin::WorldRayOrigin => BI_WORLD_RAY_ORIGIN_KHR,
        Builtin::WorldRayDirection => BI_WORLD_RAY_DIRECTION_KHR,
        Builtin::ObjectRayOrigin => BI_OBJECT_RAY_ORIGIN_KHR,
        Builtin::ObjectRayDirection => BI_OBJECT_RAY_DIRECTION_KHR,
        Builtin::RayTMin => BI_RAY_TMIN_KHR,
        Builtin::RayTMax => BI_RAY_TMAX_KHR,
        Builtin::InstanceCustomIndex => BI_INSTANCE_CUSTOM_INDEX_KHR,
        Builtin::InstanceId => BI_INSTANCE_ID,
        Builtin::PrimitiveId => BI_PRIMITIVE_ID,
        Builtin::GeometryIndex => BI_RAY_GEOMETRY_INDEX_KHR,
        Builtin::HitKind => BI_HIT_KIND_KHR,
        Builtin::IncomingRayFlags => BI_INCOMING_RAY_FLAGS_KHR,
    }
}

// ----- intrinsics -----

impl Emitter<'_> {
    fn ext(&mut self, ty: &Ty, inst: u32, operands: &[Id]) -> V {
        let ty_id = self.spv_type(ty, false);
        let glsl = self.glsl;
        let mut all = vec![glsl, inst];
        all.extend_from_slice(operands);
        let id = self.op_res(OP_EXT_INST, ty_id, &all);
        V { id, ty: ty.clone() }
    }

    fn emit_args(&mut self, args: &[Expr]) -> R<Vec<V>> {
        let mut out = Vec::new();
        for arg in args {
            out.push(self.emit_expr(arg)?);
        }
        Ok(out)
    }

    fn builtin_value(&mut self, builtin: Builtin, ty: Ty) -> V {
        let var = match self.builtin_vars.get(&builtin) {
            Some((var, _)) => *var,
            None => {
                let ty_id = self.spv_type(&ty, false);
                let ptr = self.pointer(SC_INPUT, ty_id);
                let var = self.id();
                self.global_inst(OP_VARIABLE, &[ptr, var, SC_INPUT]);
                self.decorate(var, DEC_BUILT_IN, &[builtin_number(builtin)]);
                // Vulkan requires this in intersection shaders, where reporting a hit changes it.
                if builtin == Builtin::RayTMax {
                    self.decorate(var, DEC_VOLATILE, &[]);
                }
                if builtin_number(builtin) >= 5319 {
                    self.caps.insert(CAP_RAY_TRACING_KHR);
                    self.exts.insert("SPV_KHR_ray_tracing");
                }
                self.builtin_vars.insert(builtin, (var, ty.clone()));
                var
            }
        };
        self.note(var);
        let ty_id = self.spv_type(&ty, false);
        let id = self.op_res(OP_LOAD, ty_id, &[var]);
        V { id, ty }
    }

    fn emit_intrinsic(&mut self, intrinsic: Intrinsic, args: &[Expr], ty: Ty) -> R<V> {
        match intrinsic {
            Intrinsic::Builtin(builtin) => Ok(self.builtin_value(builtin, ty)),
            Intrinsic::Std(op) => {
                let values = self.emit_args(args)?;
                let ids: Vec<Id> = values.iter().map(|v| v.id).collect();
                let float = values[0].ty.scalar() == Some(Scalar::F32);
                let signed = values[0].ty.scalar() == Some(Scalar::I32);
                let inst = match op {
                    StdOp::Abs => {
                        if float {
                            GL_F_ABS
                        } else {
                            GL_S_ABS
                        }
                    }
                    StdOp::Sign => {
                        if float {
                            GL_F_SIGN
                        } else {
                            GL_S_SIGN
                        }
                    }
                    StdOp::Floor => GL_FLOOR,
                    StdOp::Ceil => GL_CEIL,
                    StdOp::Round => GL_ROUND,
                    StdOp::Trunc => GL_TRUNC,
                    StdOp::Fract => GL_FRACT,
                    StdOp::Sqrt => GL_SQRT,
                    StdOp::InverseSqrt => GL_INVERSE_SQRT,
                    StdOp::Sin => GL_SIN,
                    StdOp::Cos => GL_COS,
                    StdOp::Tan => GL_TAN,
                    StdOp::Asin => GL_ASIN,
                    StdOp::Acos => GL_ACOS,
                    StdOp::Atan => GL_ATAN,
                    StdOp::Atan2 => GL_ATAN2,
                    StdOp::Exp => GL_EXP,
                    StdOp::Exp2 => GL_EXP2,
                    StdOp::Log => GL_LOG,
                    StdOp::Log2 => GL_LOG2,
                    StdOp::Pow => GL_POW,
                    StdOp::Min => {
                        if float {
                            GL_F_MIN
                        } else if signed {
                            GL_S_MIN
                        } else {
                            GL_U_MIN
                        }
                    }
                    StdOp::Max => {
                        if float {
                            GL_F_MAX
                        } else if signed {
                            GL_S_MAX
                        } else {
                            GL_U_MAX
                        }
                    }
                    StdOp::Clamp => {
                        if float {
                            GL_F_CLAMP
                        } else if signed {
                            GL_S_CLAMP
                        } else {
                            GL_U_CLAMP
                        }
                    }
                    StdOp::Mix => GL_F_MIX,
                    StdOp::Step => GL_STEP,
                    StdOp::SmoothStep => GL_SMOOTH_STEP,
                    StdOp::Fma => GL_FMA,
                    StdOp::Length => GL_LENGTH,
                    StdOp::Distance => GL_DISTANCE,
                    StdOp::Cross => GL_CROSS,
                    StdOp::Normalize => GL_NORMALIZE,
                    StdOp::Reflect => GL_REFLECT,
                    StdOp::Determinant => GL_DETERMINANT,
                    StdOp::Inverse => GL_MATRIX_INVERSE,
                };
                Ok(self.ext(&ty, inst, &ids))
            }
            Intrinsic::Dot => {
                let values = self.emit_args(args)?;
                let ty_id = self.spv_type(&ty, false);
                let id = self.op_res(OP_DOT, ty_id, &[values[0].id, values[1].id]);
                Ok(V { id, ty })
            }
            Intrinsic::Transpose => {
                let values = self.emit_args(args)?;
                let ty_id = self.spv_type(&ty, false);
                let id = self.op_res(OP_TRANSPOSE, ty_id, &[values[0].id]);
                Ok(V { id, ty })
            }
            Intrinsic::Select => {
                let values = self.emit_args(args)?;
                let ty_id = self.spv_type(&ty, false);
                let id = self.op_res(
                    OP_SELECT,
                    ty_id,
                    &[values[0].id, values[1].id, values[2].id],
                );
                Ok(V { id, ty })
            }
            Intrinsic::BitsToFloat | Intrinsic::FloatToBits => {
                let values = self.emit_args(args)?;
                let ty_id = self.spv_type(&ty, false);
                let id = self.op_res(OP_BITCAST, ty_id, &[values[0].id]);
                Ok(V { id, ty })
            }
            Intrinsic::ArrayLen => {
                let ExprKind::Global(id) = &args[0].kind else {
                    return Err("`len` needs a storage buffer".into());
                };
                let var = self.globals[*id].var;
                self.note(var);
                let ty_id = self.spv_type(&Ty::U32, false);
                let id = self.op_res(OP_ARRAY_LENGTH, ty_id, &[var, 0]);
                Ok(V { id, ty })
            }
            Intrinsic::Sample | Intrinsic::SampleLod => {
                let values = self.emit_args(args)?;
                let image_ty = self.spv_type(&Ty::Texture2D, false);
                let sampled_ty = match self.sampled_cache.get(&image_ty) {
                    Some(id) => *id,
                    None => {
                        let id = self.type_with(OP_TYPE_SAMPLED_IMAGE, &[image_ty]);
                        self.sampled_cache.insert(image_ty, id);
                        id
                    }
                };
                let combined =
                    self.op_res(OP_SAMPLED_IMAGE, sampled_ty, &[values[0].id, values[1].id]);
                let ty_id = self.spv_type(&ty, false);
                let id = if intrinsic == Intrinsic::Sample {
                    self.op_res(
                        OP_IMAGE_SAMPLE_IMPLICIT_LOD,
                        ty_id,
                        &[combined, values[2].id],
                    )
                } else {
                    self.op_res(
                        OP_IMAGE_SAMPLE_EXPLICIT_LOD,
                        ty_id,
                        &[combined, values[2].id, IMAGE_OPERAND_LOD, values[3].id],
                    )
                };
                Ok(V { id, ty })
            }
            Intrinsic::Texel => {
                let values = self.emit_args(args)?;
                let ty_id = self.spv_type(&ty, false);
                let id = self.op_res(
                    OP_IMAGE_FETCH,
                    ty_id,
                    &[values[0].id, values[1].id, IMAGE_OPERAND_LOD, values[2].id],
                );
                Ok(V { id, ty })
            }
            Intrinsic::TextureSize => {
                self.caps.insert(CAP_IMAGE_QUERY);
                let values = self.emit_args(args)?;
                let ty_id = self.spv_type(&ty, false);
                let id = self.op_res(
                    OP_IMAGE_QUERY_SIZE_LOD,
                    ty_id,
                    &[values[0].id, values[1].id],
                );
                Ok(V { id, ty })
            }
            Intrinsic::ImageLoad => {
                let values = self.emit_args(args)?;
                let ty_id = self.spv_type(&ty, false);
                let id = self.op_res(OP_IMAGE_READ, ty_id, &[values[0].id, values[1].id]);
                Ok(V { id, ty })
            }
            Intrinsic::ImageStore => {
                let values = self.emit_args(args)?;
                self.op(OP_IMAGE_WRITE, &[values[0].id, values[1].id, values[2].id]);
                Ok(V { id: 0, ty })
            }
            Intrinsic::ImageSize => {
                self.caps.insert(CAP_IMAGE_QUERY);
                let values = self.emit_args(args)?;
                let ty_id = self.spv_type(&ty, false);
                let id = self.op_res(OP_IMAGE_QUERY_SIZE, ty_id, &[values[0].id]);
                Ok(V { id, ty })
            }
            Intrinsic::Atomic(op) => {
                let place = self.emit_place(&args[0])?;
                let value = self.emit_expr(&args[1])?;
                let scope = self.const_u32(SCOPE_DEVICE);
                let semantics = self.const_u32(0);
                let signed = ty == Ty::I32;
                let code = match op {
                    AtomicOp::Add => OP_ATOMIC_I_ADD,
                    AtomicOp::Min => {
                        if signed {
                            OP_ATOMIC_S_MIN
                        } else {
                            OP_ATOMIC_U_MIN
                        }
                    }
                    AtomicOp::Max => {
                        if signed {
                            OP_ATOMIC_S_MAX
                        } else {
                            OP_ATOMIC_U_MAX
                        }
                    }
                    AtomicOp::And => OP_ATOMIC_AND,
                    AtomicOp::Or => OP_ATOMIC_OR,
                    AtomicOp::Xor => OP_ATOMIC_XOR,
                    AtomicOp::Exchange => OP_ATOMIC_EXCHANGE,
                };
                let ty_id = self.spv_type(&ty, false);
                let id = self.op_res(code, ty_id, &[place.ptr, scope, semantics, value.id]);
                Ok(V { id, ty })
            }
            Intrinsic::WorkgroupBarrier | Intrinsic::StorageBarrier => {
                let exec = self.const_u32(SCOPE_WORKGROUP);
                let (memory, semantics) = if intrinsic == Intrinsic::WorkgroupBarrier {
                    (SCOPE_WORKGROUP, SEM_ACQUIRE_RELEASE | SEM_WORKGROUP_MEMORY)
                } else {
                    (
                        SCOPE_DEVICE,
                        SEM_ACQUIRE_RELEASE | SEM_UNIFORM_MEMORY | SEM_WORKGROUP_MEMORY,
                    )
                };
                let memory = self.const_u32(memory);
                let semantics = self.const_u32(semantics);
                self.op(OP_CONTROL_BARRIER, &[exec, memory, semantics]);
                Ok(V { id: 0, ty })
            }
            Intrinsic::TraceRay
            | Intrinsic::ReportIntersection
            | Intrinsic::IgnoreIntersection
            | Intrinsic::TerminateRay => self.emit_ray_tracing(intrinsic, args, ty),
            Intrinsic::RayQueryInit
            | Intrinsic::RayQueryProceed
            | Intrinsic::RayQueryCommittedT
            | Intrinsic::RayQueryCommittedKind
            | Intrinsic::RayQueryCandidateKind
            | Intrinsic::RayQueryCommittedBarycentrics
            | Intrinsic::RayQueryCommittedInstanceCustomIndex
            | Intrinsic::RayQueryCommittedPrimitiveId
            | Intrinsic::RayQueryConfirm
            | Intrinsic::RayQueryTerminate => self.emit_ray_query(intrinsic, args, ty),
        }
    }

    fn emit_ray_tracing(&mut self, intrinsic: Intrinsic, args: &[Expr], ty: Ty) -> R<V> {
        self.caps.insert(CAP_RAY_TRACING_KHR);
        self.exts.insert("SPV_KHR_ray_tracing");
        match intrinsic {
            Intrinsic::TraceRay => {
                let mut ids = Vec::new();
                for arg in &args[..10] {
                    ids.push(self.emit_expr(arg)?.id);
                }
                let payload = self.emit_place(&args[10])?;
                ids.push(payload.ptr);
                self.op(OP_TRACE_RAY_KHR, &ids);
                Ok(V { id: 0, ty })
            }
            Intrinsic::ReportIntersection => {
                let values = self.emit_args(args)?;
                let ty_id = self.spv_type(&ty, false);
                let id = self.op_res(
                    OP_REPORT_INTERSECTION_KHR,
                    ty_id,
                    &[values[0].id, values[1].id],
                );
                Ok(V { id, ty })
            }
            Intrinsic::IgnoreIntersection => {
                self.terminate(OP_IGNORE_INTERSECTION_KHR, &[]);
                Ok(V { id: 0, ty })
            }
            _ => {
                self.terminate(OP_TERMINATE_RAY_KHR, &[]);
                Ok(V { id: 0, ty })
            }
        }
    }

    fn emit_ray_query(&mut self, intrinsic: Intrinsic, args: &[Expr], ty: Ty) -> R<V> {
        self.caps.insert(CAP_RAY_QUERY_KHR);
        self.exts.insert("SPV_KHR_ray_query");
        let query = self.emit_place(&args[0])?.ptr;
        let committed = self.const_u32(1);
        let ty_id = self.spv_type(&ty, false);
        let id = match intrinsic {
            Intrinsic::RayQueryInit => {
                let mut ops = vec![query];
                for arg in &args[1..] {
                    ops.push(self.emit_expr(arg)?.id);
                }
                self.op(OP_RAY_QUERY_INITIALIZE_KHR, &ops);
                0
            }
            Intrinsic::RayQueryProceed => self.op_res(OP_RAY_QUERY_PROCEED_KHR, ty_id, &[query]),
            Intrinsic::RayQueryCommittedT => self.op_res(
                OP_RAY_QUERY_GET_INTERSECTION_TKHR,
                ty_id,
                &[query, committed],
            ),
            Intrinsic::RayQueryCommittedKind => self.op_res(
                OP_RAY_QUERY_GET_INTERSECTION_TYPE_KHR,
                ty_id,
                &[query, committed],
            ),
            Intrinsic::RayQueryCandidateKind => {
                let candidate = self.const_u32(0);
                self.op_res(
                    OP_RAY_QUERY_GET_INTERSECTION_TYPE_KHR,
                    ty_id,
                    &[query, candidate],
                )
            }
            Intrinsic::RayQueryCommittedBarycentrics => self.op_res(
                OP_RAY_QUERY_GET_INTERSECTION_BARYCENTRICS_KHR,
                ty_id,
                &[query, committed],
            ),
            Intrinsic::RayQueryCommittedInstanceCustomIndex => self.op_res(
                OP_RAY_QUERY_GET_INTERSECTION_INSTANCE_CUSTOM_INDEX_KHR,
                ty_id,
                &[query, committed],
            ),
            Intrinsic::RayQueryCommittedPrimitiveId => self.op_res(
                OP_RAY_QUERY_GET_INTERSECTION_PRIMITIVE_INDEX_KHR,
                ty_id,
                &[query, committed],
            ),
            Intrinsic::RayQueryConfirm => {
                self.op(OP_RAY_QUERY_CONFIRM_INTERSECTION_KHR, &[query]);
                0
            }
            _ => {
                self.op(OP_RAY_QUERY_TERMINATE_KHR, &[query]);
                0
            }
        };
        Ok(V { id, ty })
    }
}

// ----- module assembly -----

impl Emitter<'_> {
    fn closure_refs(&self, index: usize) -> BTreeSet<Id> {
        let mut seen = BTreeSet::new();
        let mut refs = BTreeSet::new();
        let mut stack = vec![index];
        while let Some(current) = stack.pop() {
            if !seen.insert(current) {
                continue;
            }
            refs.extend(self.fn_refs[current].iter().copied());
            stack.extend(self.fn_calls[current].iter().copied());
        }
        refs
    }

    fn finish(mut self) -> R<Emitted> {
        let mut entries = Vec::new();
        let mut entry_words = Vec::new();
        let mut mode_words = Vec::new();
        for (index, function) in self.p.functions.iter().enumerate() {
            let Some(entry) = &function.entry else {
                continue;
            };
            let model = match entry.stage {
                Stage::Vertex => EM_VERTEX,
                Stage::Fragment => EM_FRAGMENT,
                Stage::Compute => EM_GL_COMPUTE,
                Stage::RayGeneration => EM_RAY_GENERATION_KHR,
                Stage::Miss => EM_MISS_KHR,
                Stage::ClosestHit => EM_CLOSEST_HIT_KHR,
                Stage::AnyHit => EM_ANY_HIT_KHR,
                Stage::Intersection => EM_INTERSECTION_KHR,
            };
            if entry.stage.is_ray_tracing() {
                self.caps.insert(CAP_RAY_TRACING_KHR);
                self.exts.insert("SPV_KHR_ray_tracing");
            }
            let mut interface: BTreeSet<Id> = self.closure_refs(index);
            interface.extend(self.entry_io[index].iter().copied());
            let mut operands = vec![model, self.fn_ids[index]];
            operands.extend(words_of_str(&function.name));
            operands.extend(interface);
            push_inst(&mut entry_words, OP_ENTRY_POINT, &operands);
            let id = self.fn_ids[index];
            match entry.stage {
                Stage::Compute => {
                    let size = entry.workgroup_size;
                    push_inst(
                        &mut mode_words,
                        OP_EXECUTION_MODE,
                        &[id, XM_LOCAL_SIZE, size[0], size[1], size[2]],
                    );
                }
                Stage::Fragment => {
                    push_inst(
                        &mut mode_words,
                        OP_EXECUTION_MODE,
                        &[id, XM_ORIGIN_UPPER_LEFT],
                    );
                    if entry
                        .outputs
                        .iter()
                        .any(|o| o.binding == IoBinding::Builtin(Builtin::FragDepth))
                    {
                        push_inst(
                            &mut mode_words,
                            OP_EXECUTION_MODE,
                            &[id, XM_DEPTH_REPLACING],
                        );
                    }
                }
                _ => {}
            }
            entries.push(EntryReflect {
                name: function.name.clone(),
                stage: entry.stage,
                workgroup_size: entry.workgroup_size,
            });
        }

        let mut words = vec![0x0723_0203, 0x0001_0500, 0, self.next_id + 1, 0];
        for cap in &self.caps {
            push_inst(&mut words, OP_CAPABILITY, &[*cap]);
        }
        for ext in &self.exts {
            push_inst(&mut words, OP_EXTENSION, &words_of_str(ext));
        }
        let mut import = vec![self.glsl];
        import.extend(words_of_str("GLSL.std.450"));
        push_inst(&mut words, OP_EXT_INST_IMPORT, &import);
        push_inst(&mut words, OP_MEMORY_MODEL, &[0, 1]);
        words.extend(entry_words);
        words.extend(mode_words);
        words.extend(self.annotations);
        words.extend(self.globals_section);
        words.extend(self.functions);

        let mut bindings = Vec::new();
        let mut push_size = 0;
        for global in &self.p.globals {
            let (binding, kind) = match global.kind {
                GlobalKind::Storage { binding, read_only } => {
                    (binding, ReflectKind::StorageBuffer { read_only })
                }
                GlobalKind::Uniform { binding } => (binding, ReflectKind::UniformBuffer),
                GlobalKind::Texture { binding } => (binding, ReflectKind::SampledTexture),
                GlobalKind::Sampler { binding } => (binding, ReflectKind::Sampler),
                GlobalKind::StorageTexture { binding, .. } => {
                    (binding, ReflectKind::StorageTexture)
                }
                GlobalKind::Accel { binding } => (binding, ReflectKind::AccelerationStructure),
                GlobalKind::Push => {
                    push_size = layout::align_size(self.p, &global.ty).1;
                    continue;
                }
                _ => continue,
            };
            bindings.push(BindingReflect {
                binding,
                name: global.name.clone(),
                kind,
            });
        }
        bindings.sort_by_key(|b| b.binding);
        Ok(Emitted {
            words,
            entries,
            bindings,
            push_size,
        })
    }
}
