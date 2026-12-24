//! Calls the language provides itself: type constructors, math, textures, atomics, barriers,
//! shader stage inputs and ray tracing. Each is resolved here into an `Intrinsic` with checked
//! argument types; the emitters only see the resolved form.

use super::ast;
use super::check::{Checker, FnCtx, Use, plain};
use super::ir::*;
use super::lex::{Result, error};

const BUILTIN_VALUES: &[(&str, Builtin, Ty)] = &[
    (
        "global_invocation_id",
        Builtin::GlobalInvocationId,
        Ty::Vec(Scalar::U32, 3),
    ),
    (
        "local_invocation_id",
        Builtin::LocalInvocationId,
        Ty::Vec(Scalar::U32, 3),
    ),
    (
        "workgroup_id",
        Builtin::WorkgroupId,
        Ty::Vec(Scalar::U32, 3),
    ),
    (
        "num_workgroups",
        Builtin::NumWorkgroups,
        Ty::Vec(Scalar::U32, 3),
    ),
    (
        "local_invocation_index",
        Builtin::LocalInvocationIndex,
        Ty::U32,
    ),
    ("vertex_index", Builtin::VertexIndex, Ty::U32),
    ("instance_index", Builtin::InstanceIndex, Ty::U32),
    ("front_facing", Builtin::FrontFacing, Ty::Bool),
    ("launch_id", Builtin::LaunchId, Ty::Vec(Scalar::U32, 3)),
    ("launch_size", Builtin::LaunchSize, Ty::Vec(Scalar::U32, 3)),
    (
        "world_ray_origin",
        Builtin::WorldRayOrigin,
        Ty::Vec(Scalar::F32, 3),
    ),
    (
        "world_ray_direction",
        Builtin::WorldRayDirection,
        Ty::Vec(Scalar::F32, 3),
    ),
    (
        "object_ray_origin",
        Builtin::ObjectRayOrigin,
        Ty::Vec(Scalar::F32, 3),
    ),
    (
        "object_ray_direction",
        Builtin::ObjectRayDirection,
        Ty::Vec(Scalar::F32, 3),
    ),
    ("ray_t_min", Builtin::RayTMin, Ty::F32),
    ("ray_t_max", Builtin::RayTMax, Ty::F32),
    (
        "instance_custom_index",
        Builtin::InstanceCustomIndex,
        Ty::U32,
    ),
    ("instance_id", Builtin::InstanceId, Ty::U32),
    ("primitive_id", Builtin::PrimitiveId, Ty::U32),
    ("geometry_index", Builtin::GeometryIndex, Ty::U32),
    ("hit_kind", Builtin::HitKind, Ty::U32),
    ("ray_flags", Builtin::IncomingRayFlags, Ty::U32),
];

const STD_UNARY_FLOAT: &[(&str, StdOp)] = &[
    ("sqrt", StdOp::Sqrt),
    ("inversesqrt", StdOp::InverseSqrt),
    ("floor", StdOp::Floor),
    ("ceil", StdOp::Ceil),
    ("round", StdOp::Round),
    ("trunc", StdOp::Trunc),
    ("fract", StdOp::Fract),
    ("sin", StdOp::Sin),
    ("cos", StdOp::Cos),
    ("tan", StdOp::Tan),
    ("asin", StdOp::Asin),
    ("acos", StdOp::Acos),
    ("atan", StdOp::Atan),
    ("exp", StdOp::Exp),
    ("exp2", StdOp::Exp2),
    ("log", StdOp::Log),
    ("log2", StdOp::Log2),
    ("normalize", StdOp::Normalize),
];

const STD_BINARY_FLOAT: &[(&str, StdOp)] = &[
    ("pow", StdOp::Pow),
    ("atan2", StdOp::Atan2),
    ("step", StdOp::Step),
    ("reflect", StdOp::Reflect),
];

const OTHER_NAMES: &[&str] = &[
    "abs",
    "sign",
    "min",
    "max",
    "clamp",
    "saturate",
    "mix",
    "smoothstep",
    "fma",
    "length",
    "distance",
    "cross",
    "dot",
    "determinant",
    "inverse",
    "transpose",
    "select",
    "float_bits",
    "bits_float",
    "len",
    "sample",
    "sample_lod",
    "texel",
    "texture_size",
    "image_load",
    "image_store",
    "image_size",
    "atomic_add",
    "atomic_min",
    "atomic_max",
    "atomic_and",
    "atomic_or",
    "atomic_xor",
    "atomic_exchange",
    "workgroup_barrier",
    "storage_barrier",
    "trace_ray",
    "report_intersection",
    "ignore_intersection",
    "terminate_ray",
    "discard",
    "ray_query",
    "ray_query_initialize",
    "ray_query_proceed",
    "ray_query_committed_t",
    "ray_query_committed_kind",
    "ray_query_candidate_kind",
    "ray_query_committed_barycentrics",
    "ray_query_committed_instance_custom_index",
    "ray_query_committed_primitive_id",
    "ray_query_confirm",
    "ray_query_terminate",
    "vec2",
    "vec3",
    "vec4",
    "ivec2",
    "ivec3",
    "ivec4",
    "uvec2",
    "uvec3",
    "uvec4",
    "mat2",
    "mat3",
    "mat4",
];

pub(crate) fn is_builtin_name(name: &str) -> bool {
    OTHER_NAMES.contains(&name)
        || BUILTIN_VALUES.iter().any(|(n, ..)| *n == name)
        || STD_UNARY_FLOAT.iter().any(|(n, _)| *n == name)
        || STD_BINARY_FLOAT.iter().any(|(n, _)| *n == name)
}

pub(crate) fn builtin_name(builtin: Builtin) -> &'static str {
    BUILTIN_VALUES
        .iter()
        .find(|(_, b, _)| *b == builtin)
        .map_or("builtin", |(name, ..)| name)
}

pub(crate) fn intrinsic_name(intrinsic: Intrinsic) -> &'static str {
    match intrinsic {
        Intrinsic::WorkgroupBarrier => "workgroup_barrier",
        Intrinsic::TraceRay => "trace_ray",
        Intrinsic::ReportIntersection => "report_intersection",
        Intrinsic::IgnoreIntersection => "ignore_intersection",
        Intrinsic::TerminateRay => "terminate_ray",
        _ => "this call",
    }
}

fn is_place(expr: &Expr) -> bool {
    match &expr.kind {
        ExprKind::Local(_) | ExprKind::Global(_) => true,
        ExprKind::Field(base, _) | ExprKind::Index(base, _) => is_place(base),
        _ => false,
    }
}

struct Call<'a> {
    name: &'a str,
    tok: usize,
}

impl Call<'_> {
    fn arity(&self, args: &[ast::Expr], n: usize) -> Result<()> {
        if args.len() == n {
            Ok(())
        } else {
            error(
                self.tok,
                format!(
                    "`{}` takes {n} argument{}, found {}",
                    self.name,
                    if n == 1 { "" } else { "s" },
                    args.len()
                ),
            )
        }
    }
}

fn typed(ck: &Checker, e: Expr, want: &Ty, tok: usize) -> Result<Expr> {
    let mut e = e;
    ck.coerce(&mut e, want, tok)?;
    Ok(e)
}

fn splat(e: Expr, vector: &Ty) -> Expr {
    plain(ExprKind::Construct(vec![e]), vector.clone())
}

/// Checks `args` as the operands of a function over one generic type: scalars or vectors of a
/// single scalar kind, where scalars are splatted to match a vector operand.
fn gen_args(
    ck: &mut Checker,
    ctx: &mut FnCtx,
    call: &Call,
    args: &[ast::Expr],
    allow: fn(&Ty) -> bool,
) -> Result<(Vec<Expr>, Ty)> {
    let mut exprs = Vec::new();
    for arg in args {
        exprs.push(ck.expr(ctx, arg, None)?);
    }
    let anchor = exprs
        .iter()
        .find(|e| !e.flexible)
        .or_else(|| exprs.first())
        .map(|e| e.ty.clone())
        .unwrap_or(Ty::Void);
    let vector = exprs
        .iter()
        .find(|e| e.ty.is_vector())
        .map(|e| e.ty.clone());
    let scalar_ty = match anchor.scalar() {
        Some(s) => Ty::from_scalar(s),
        None => Ty::Void,
    };
    let target = vector.unwrap_or(anchor);
    let mut out = Vec::new();
    for e in exprs {
        let mut e = if e.flexible {
            typed(ck, e, &scalar_ty, call.tok)?
        } else {
            e
        };
        if e.ty.is_numeric_scalar() && target.is_vector() && e.ty == scalar_ty {
            e = splat(e, &target);
        }
        if e.ty != target {
            return error(
                call.tok,
                format!(
                    "`{}` needs arguments of one type, found `{}` and `{}`",
                    call.name,
                    ck.ty_name(&target),
                    ck.ty_name(&e.ty)
                ),
            );
        }
        out.push(e);
    }
    if !allow(&target) {
        return error(
            call.tok,
            format!("`{}` doesn't accept `{}`", call.name, ck.ty_name(&target)),
        );
    }
    Ok((out, target))
}

fn is_float_gen(ty: &Ty) -> bool {
    ty.is_float_like()
}

fn is_signed_gen(ty: &Ty) -> bool {
    matches!(ty.scalar(), Some(Scalar::F32 | Scalar::I32))
}

fn is_numeric_gen(ty: &Ty) -> bool {
    ty.scalar().is_some()
}

pub(crate) fn call(
    ck: &mut Checker,
    ctx: &mut FnCtx,
    name: &str,
    args: &[ast::Expr],
    tok: usize,
    _expect: Option<&Ty>,
) -> Result<Expr> {
    let call = Call { name, tok };

    if let Some((_, builtin, ty)) = BUILTIN_VALUES.iter().find(|(n, ..)| *n == name) {
        call.arity(args, 0)?;
        ctx.uses.push((Use::Builtin(*builtin), tok));
        return Ok(plain(
            ExprKind::Intrinsic(Intrinsic::Builtin(*builtin), Vec::new()),
            ty.clone(),
        ));
    }
    if let Some((_, op)) = STD_UNARY_FLOAT.iter().find(|(n, _)| *n == name) {
        call.arity(args, 1)?;
        let (exprs, ty) = gen_args(ck, ctx, &call, args, is_float_gen)?;
        return Ok(plain(ExprKind::Intrinsic(Intrinsic::Std(*op), exprs), ty));
    }
    if let Some((_, op)) = STD_BINARY_FLOAT.iter().find(|(n, _)| *n == name) {
        call.arity(args, 2)?;
        let (exprs, ty) = gen_args(ck, ctx, &call, args, is_float_gen)?;
        return Ok(plain(ExprKind::Intrinsic(Intrinsic::Std(*op), exprs), ty));
    }

    match name {
        "vec2" | "vec3" | "vec4" | "ivec2" | "ivec3" | "ivec4" | "uvec2" | "uvec3" | "uvec4" => {
            constructor_vec(ck, ctx, &call, args)
        }
        "mat2" | "mat3" | "mat4" => constructor_mat(ck, ctx, &call, args),
        "abs" => math_gen(ck, ctx, &call, args, 1, StdOp::Abs, is_signed_gen),
        "sign" => math_gen(ck, ctx, &call, args, 1, StdOp::Sign, is_signed_gen),
        "min" => math_gen(ck, ctx, &call, args, 2, StdOp::Min, is_numeric_gen),
        "max" => math_gen(ck, ctx, &call, args, 2, StdOp::Max, is_numeric_gen),
        "clamp" => math_gen(ck, ctx, &call, args, 3, StdOp::Clamp, is_numeric_gen),
        "mix" => math_gen(ck, ctx, &call, args, 3, StdOp::Mix, is_float_gen),
        "smoothstep" => math_gen(ck, ctx, &call, args, 3, StdOp::SmoothStep, is_float_gen),
        "fma" => math_gen(ck, ctx, &call, args, 3, StdOp::Fma, is_float_gen),
        "saturate" => {
            call.arity(args, 1)?;
            let (mut exprs, ty) = gen_args(ck, ctx, &call, args, is_float_gen)?;
            let zero = plain(ExprKind::F32(0.0), Ty::F32);
            let one = plain(ExprKind::F32(1.0), Ty::F32);
            let (zero, one) = if ty.is_vector() {
                (splat(zero, &ty), splat(one, &ty))
            } else {
                (zero, one)
            };
            exprs.push(zero);
            exprs.push(one);
            Ok(plain(
                ExprKind::Intrinsic(Intrinsic::Std(StdOp::Clamp), exprs),
                ty,
            ))
        }
        "length" => {
            call.arity(args, 1)?;
            let (exprs, _) = gen_args(ck, ctx, &call, args, is_float_gen)?;
            Ok(plain(
                ExprKind::Intrinsic(Intrinsic::Std(StdOp::Length), exprs),
                Ty::F32,
            ))
        }
        "distance" => {
            call.arity(args, 2)?;
            let (exprs, _) = gen_args(ck, ctx, &call, args, is_float_gen)?;
            Ok(plain(
                ExprKind::Intrinsic(Intrinsic::Std(StdOp::Distance), exprs),
                Ty::F32,
            ))
        }
        "dot" => {
            call.arity(args, 2)?;
            let (exprs, ty) =
                gen_args(ck, ctx, &call, args, |t| t.is_float_like() && t.is_vector())?;
            let _ = ty;
            Ok(plain(ExprKind::Intrinsic(Intrinsic::Dot, exprs), Ty::F32))
        }
        "cross" => {
            call.arity(args, 2)?;
            let (exprs, ty) = gen_args(ck, ctx, &call, args, |t| *t == Ty::Vec(Scalar::F32, 3))?;
            Ok(plain(
                ExprKind::Intrinsic(Intrinsic::Std(StdOp::Cross), exprs),
                ty,
            ))
        }
        "determinant" | "inverse" | "transpose" => {
            call.arity(args, 1)?;
            let value = ck.expr(ctx, &args[0], None)?;
            if !matches!(value.ty, Ty::Mat(_)) {
                return error(tok, format!("`{name}` needs a matrix"));
            }
            let (intrinsic, ty) = match name {
                "determinant" => (Intrinsic::Std(StdOp::Determinant), Ty::F32),
                "inverse" => (Intrinsic::Std(StdOp::Inverse), value.ty.clone()),
                _ => (Intrinsic::Transpose, value.ty.clone()),
            };
            Ok(plain(ExprKind::Intrinsic(intrinsic, vec![value]), ty))
        }
        "select" => {
            call.arity(args, 3)?;
            let cond = ck.expr(ctx, &args[0], Some(&Ty::Bool))?;
            if cond.ty != Ty::Bool {
                return error(tok, "the first argument of `select` is a `bool`");
            }
            let (mut exprs, ty) = gen_args(ck, ctx, &call, &args[1..], |t| {
                t.scalar().is_some() || *t == Ty::Bool
            })?;
            exprs.insert(0, cond);
            Ok(plain(ExprKind::Intrinsic(Intrinsic::Select, exprs), ty))
        }
        "float_bits" | "bits_float" => {
            call.arity(args, 1)?;
            let (from, to, intrinsic) = if name == "float_bits" {
                (Ty::F32, Ty::U32, Intrinsic::FloatToBits)
            } else {
                (Ty::U32, Ty::F32, Intrinsic::BitsToFloat)
            };
            let value = ck.expr(ctx, &args[0], Some(&from))?;
            let value = typed(ck, value, &from, tok)?;
            Ok(plain(ExprKind::Intrinsic(intrinsic, vec![value]), to))
        }
        "len" => {
            call.arity(args, 1)?;
            let value = ck.expr(ctx, &args[0], None)?;
            match &value.ty {
                Ty::RuntimeArray(_) => Ok(plain(
                    ExprKind::Intrinsic(Intrinsic::ArrayLen, vec![value]),
                    Ty::U32,
                )),
                Ty::Array(_, n) => Ok(plain(ExprKind::U32(*n), Ty::U32)),
                _ => error(tok, "`len` takes an array"),
            }
        }
        "sample" | "sample_lod" | "texel" | "texture_size" => texture_call(ck, ctx, &call, args),
        "image_load" | "image_store" | "image_size" => image_call(ck, ctx, &call, args),
        "atomic_add" | "atomic_min" | "atomic_max" | "atomic_and" | "atomic_or" | "atomic_xor"
        | "atomic_exchange" => atomic_call(ck, ctx, &call, args),
        "workgroup_barrier" | "storage_barrier" => {
            call.arity(args, 0)?;
            let intrinsic = if name == "workgroup_barrier" {
                Intrinsic::WorkgroupBarrier
            } else {
                Intrinsic::StorageBarrier
            };
            ctx.uses.push((Use::Intrinsic(intrinsic), tok));
            Ok(plain(ExprKind::Intrinsic(intrinsic, Vec::new()), Ty::Void))
        }
        "discard" => {
            call.arity(args, 0)?;
            ctx.uses.push((Use::Discard, tok));
            Ok(plain(
                ExprKind::Intrinsic(Intrinsic::IgnoreIntersection, Vec::new()),
                Ty::Void,
            ))
            .map(|mut e| {
                e.kind = ExprKind::Block(Block {
                    stmts: vec![Stmt::Discard],
                    tail: None,
                });
                e
            })
        }
        _ => ray_call(ck, ctx, &call, args).and_then(|found| match found {
            Some(expr) => Ok(expr),
            None => error(tok, format!("unknown function `{name}`")),
        }),
    }
}

fn math_gen(
    ck: &mut Checker,
    ctx: &mut FnCtx,
    call: &Call,
    args: &[ast::Expr],
    arity: usize,
    op: StdOp,
    allow: fn(&Ty) -> bool,
) -> Result<Expr> {
    call.arity(args, arity)?;
    let (exprs, ty) = gen_args(ck, ctx, call, args, allow)?;
    Ok(plain(ExprKind::Intrinsic(Intrinsic::Std(op), exprs), ty))
}

fn constructor_vec(
    ck: &mut Checker,
    ctx: &mut FnCtx,
    call: &Call,
    args: &[ast::Expr],
) -> Result<Expr> {
    let ty = match call.name {
        "vec2" => Ty::Vec(Scalar::F32, 2),
        "vec3" => Ty::Vec(Scalar::F32, 3),
        "vec4" => Ty::Vec(Scalar::F32, 4),
        "ivec2" => Ty::Vec(Scalar::I32, 2),
        "ivec3" => Ty::Vec(Scalar::I32, 3),
        "ivec4" => Ty::Vec(Scalar::I32, 4),
        "uvec2" => Ty::Vec(Scalar::U32, 2),
        "uvec3" => Ty::Vec(Scalar::U32, 3),
        _ => Ty::Vec(Scalar::U32, 4),
    };
    let (scalar, n) = match ty {
        Ty::Vec(scalar, n) => (scalar, n as usize),
        _ => unreachable!("matched above"),
    };
    let scalar_ty = Ty::from_scalar(scalar);
    let mut parts = Vec::new();
    let mut total = 0;
    for arg in args {
        let mut e = ck.expr(ctx, arg, Some(&scalar_ty))?;
        if e.flexible {
            e = typed(ck, e, &scalar_ty, call.tok)?;
        }
        if e.ty != scalar_ty && !(e.ty.is_vector() && e.ty.scalar() == Some(scalar)) {
            return error(
                arg.tok,
                format!(
                    "`{}` is built from `{}` values, found `{}`",
                    call.name,
                    ck.ty_name(&scalar_ty),
                    ck.ty_name(&e.ty)
                ),
            );
        }
        total += e.ty.components() as usize;
        parts.push(e);
    }
    let splat_ok = parts.len() == 1 && total == 1;
    if total != n && !splat_ok {
        return error(
            call.tok,
            format!("`{}` needs {n} components, found {total}", call.name),
        );
    }
    Ok(plain(ExprKind::Construct(parts), ty))
}

fn constructor_mat(
    ck: &mut Checker,
    ctx: &mut FnCtx,
    call: &Call,
    args: &[ast::Expr],
) -> Result<Expr> {
    let n: u8 = match call.name {
        "mat2" => 2,
        "mat3" => 3,
        _ => 4,
    };
    call.arity(args, n as usize)?;
    let column = Ty::Vec(Scalar::F32, n);
    let mut parts = Vec::new();
    for arg in args {
        let e = ck.expr(ctx, arg, Some(&column))?;
        parts.push(typed(ck, e, &column, arg.tok)?);
    }
    Ok(plain(ExprKind::Construct(parts), Ty::Mat(n)))
}

fn texture_call(
    ck: &mut Checker,
    ctx: &mut FnCtx,
    call: &Call,
    args: &[ast::Expr],
) -> Result<Expr> {
    let (intrinsic, arity, ret) = match call.name {
        "sample" => (Intrinsic::Sample, 3, Ty::Vec(Scalar::F32, 4)),
        "sample_lod" => (Intrinsic::SampleLod, 4, Ty::Vec(Scalar::F32, 4)),
        "texel" => (Intrinsic::Texel, 3, Ty::Vec(Scalar::F32, 4)),
        _ => (Intrinsic::TextureSize, 2, Ty::Vec(Scalar::U32, 2)),
    };
    call.arity(args, arity)?;
    let texture = ck.expr(ctx, &args[0], None)?;
    if texture.ty != Ty::Texture2D {
        return error(
            call.tok,
            format!("`{}` needs a `Texture2D` first", call.name),
        );
    }
    let mut exprs = vec![texture];
    let mut next = 1;
    if matches!(intrinsic, Intrinsic::Sample | Intrinsic::SampleLod) {
        let sampler = ck.expr(ctx, &args[1], None)?;
        if sampler.ty != Ty::Sampler {
            return error(
                call.tok,
                format!("`{}` needs a `Sampler` second", call.name),
            );
        }
        exprs.push(sampler);
        next = 2;
    }
    match intrinsic {
        Intrinsic::Sample | Intrinsic::SampleLod => {
            let uv = ck.expr(ctx, &args[next], None)?;
            exprs.push(typed(ck, uv, &Ty::Vec(Scalar::F32, 2), call.tok)?);
            if intrinsic == Intrinsic::SampleLod {
                let lod = ck.expr(ctx, &args[3], Some(&Ty::F32))?;
                exprs.push(typed(ck, lod, &Ty::F32, call.tok)?);
            } else {
                ctx.uses.push((Use::ImplicitLod, call.tok));
            }
        }
        Intrinsic::Texel => {
            let coord = ck.expr(ctx, &args[1], None)?;
            if !(coord.ty == Ty::Vec(Scalar::I32, 2) || coord.ty == Ty::Vec(Scalar::U32, 2)) {
                return error(call.tok, "`texel` needs an `ivec2` or `uvec2` coordinate");
            }
            exprs.push(coord);
            let lod = ck.expr(ctx, &args[2], Some(&Ty::I32))?;
            exprs.push(typed(ck, lod, &Ty::I32, call.tok)?);
        }
        _ => {
            let lod = ck.expr(ctx, &args[1], Some(&Ty::U32))?;
            exprs.push(typed(ck, lod, &Ty::U32, call.tok)?);
        }
    }
    Ok(plain(ExprKind::Intrinsic(intrinsic, exprs), ret))
}

fn image_call(ck: &mut Checker, ctx: &mut FnCtx, call: &Call, args: &[ast::Expr]) -> Result<Expr> {
    let arity = match call.name {
        "image_load" => 2,
        "image_store" => 3,
        _ => 1,
    };
    call.arity(args, arity)?;
    let image = ck.expr(ctx, &args[0], None)?;
    let Ty::StorageTexture(format) = image.ty else {
        return error(
            call.tok,
            format!("`{}` needs a `StorageTexture2D`", call.name),
        );
    };
    let texel = match format {
        ImageFormat::R32u => Ty::Vec(Scalar::U32, 4),
        _ => Ty::Vec(Scalar::F32, 4),
    };
    let mut exprs = vec![image];
    if arity >= 2 {
        let coord = ck.expr(ctx, &args[1], None)?;
        if !(coord.ty == Ty::Vec(Scalar::I32, 2) || coord.ty == Ty::Vec(Scalar::U32, 2)) {
            return error(
                call.tok,
                format!("`{}` needs an `ivec2` or `uvec2` coordinate", call.name),
            );
        }
        exprs.push(coord);
    }
    match call.name {
        "image_load" => Ok(plain(
            ExprKind::Intrinsic(Intrinsic::ImageLoad, exprs),
            texel,
        )),
        "image_store" => {
            let value = ck.expr(ctx, &args[2], Some(&texel))?;
            exprs.push(typed(ck, value, &texel, call.tok)?);
            Ok(plain(
                ExprKind::Intrinsic(Intrinsic::ImageStore, exprs),
                Ty::Void,
            ))
        }
        _ => Ok(plain(
            ExprKind::Intrinsic(Intrinsic::ImageSize, exprs),
            Ty::Vec(Scalar::U32, 2),
        )),
    }
}

fn atomic_call(ck: &mut Checker, ctx: &mut FnCtx, call: &Call, args: &[ast::Expr]) -> Result<Expr> {
    call.arity(args, 2)?;
    let place = ck.expr(ctx, &args[0], None)?;
    if !is_place(&place) || !matches!(place.ty, Ty::U32 | Ty::I32) {
        return error(
            call.tok,
            "atomics work on a `u32` or `i32` variable, element or field",
        );
    }
    let rooted_in_memory = root_global(&place).is_some_and(|id| {
        matches!(
            ck.globals[id].kind,
            GlobalKind::Storage {
                read_only: false,
                ..
            } | GlobalKind::Workgroup
        )
    });
    if !rooted_in_memory {
        return error(call.tok, "atomics need storage buffer or workgroup memory");
    }
    let value = ck.expr(ctx, &args[1], Some(&place.ty))?;
    let value = typed(ck, value, &place.ty, call.tok)?;
    let op = match call.name {
        "atomic_add" => AtomicOp::Add,
        "atomic_min" => AtomicOp::Min,
        "atomic_max" => AtomicOp::Max,
        "atomic_and" => AtomicOp::And,
        "atomic_or" => AtomicOp::Or,
        "atomic_xor" => AtomicOp::Xor,
        _ => AtomicOp::Exchange,
    };
    let ty = place.ty.clone();
    Ok(plain(
        ExprKind::Intrinsic(Intrinsic::Atomic(op), vec![place, value]),
        ty,
    ))
}

fn root_global(expr: &Expr) -> Option<GlobalId> {
    match &expr.kind {
        ExprKind::Global(id) => Some(*id),
        ExprKind::Field(base, _) | ExprKind::Index(base, _) => root_global(base),
        _ => None,
    }
}

fn ray_call(
    ck: &mut Checker,
    ctx: &mut FnCtx,
    call: &Call,
    args: &[ast::Expr],
) -> Result<Option<Expr>> {
    let tok = call.tok;
    let name = call.name;
    let expr = match name {
        "trace_ray" => {
            call.arity(args, 11)?;
            let scene = ck.expr(ctx, &args[0], None)?;
            if scene.ty != Ty::Accel {
                return error(tok, "the first argument of `trace_ray` is an `Accel`");
            }
            let mut exprs = vec![scene];
            let wants = [
                Ty::U32,
                Ty::U32,
                Ty::U32,
                Ty::U32,
                Ty::U32,
                Ty::Vec(Scalar::F32, 3),
                Ty::F32,
                Ty::Vec(Scalar::F32, 3),
                Ty::F32,
            ];
            for (arg, want) in args[1..10].iter().zip(&wants) {
                let e = ck.expr(ctx, arg, Some(want))?;
                exprs.push(typed(ck, e, want, arg.tok)?);
            }
            let payload = ck.expr(ctx, &args[10], None)?;
            let is_payload = matches!(
                payload.kind,
                ExprKind::Global(id) if matches!(ck.globals[id].kind, GlobalKind::Payload { .. })
            );
            if !is_payload {
                return error(
                    args[10].tok,
                    "the last argument of `trace_ray` is a `#[payload(n)]` static",
                );
            }
            exprs.push(payload);
            ctx.uses.push((Use::Intrinsic(Intrinsic::TraceRay), tok));
            plain(ExprKind::Intrinsic(Intrinsic::TraceRay, exprs), Ty::Void)
        }
        "report_intersection" => {
            call.arity(args, 2)?;
            let t = ck.expr(ctx, &args[0], Some(&Ty::F32))?;
            let kind = ck.expr(ctx, &args[1], Some(&Ty::U32))?;
            let exprs = vec![
                typed(ck, t, &Ty::F32, tok)?,
                typed(ck, kind, &Ty::U32, tok)?,
            ];
            ctx.uses
                .push((Use::Intrinsic(Intrinsic::ReportIntersection), tok));
            plain(
                ExprKind::Intrinsic(Intrinsic::ReportIntersection, exprs),
                Ty::Bool,
            )
        }
        "ignore_intersection" | "terminate_ray" => {
            call.arity(args, 0)?;
            let intrinsic = if name == "ignore_intersection" {
                Intrinsic::IgnoreIntersection
            } else {
                Intrinsic::TerminateRay
            };
            ctx.uses.push((Use::Intrinsic(intrinsic), tok));
            plain(ExprKind::Intrinsic(intrinsic, Vec::new()), Ty::Void)
        }
        "ray_query" => {
            call.arity(args, 0)?;
            plain(ExprKind::Construct(Vec::new()), Ty::RayQuery)
        }
        "ray_query_initialize" => {
            call.arity(args, 8)?;
            let query = query_arg(ck, ctx, call, &args[0])?;
            let scene = ck.expr(ctx, &args[1], None)?;
            if scene.ty != Ty::Accel {
                return error(
                    tok,
                    "the second argument of `ray_query_initialize` is an `Accel`",
                );
            }
            let mut exprs = vec![query, scene];
            let wants = [
                Ty::U32,
                Ty::U32,
                Ty::Vec(Scalar::F32, 3),
                Ty::F32,
                Ty::Vec(Scalar::F32, 3),
                Ty::F32,
            ];
            for (arg, want) in args[2..].iter().zip(&wants) {
                let e = ck.expr(ctx, arg, Some(want))?;
                exprs.push(typed(ck, e, want, arg.tok)?);
            }
            plain(
                ExprKind::Intrinsic(Intrinsic::RayQueryInit, exprs),
                Ty::Void,
            )
        }
        "ray_query_proceed"
        | "ray_query_committed_t"
        | "ray_query_committed_kind"
        | "ray_query_candidate_kind"
        | "ray_query_committed_barycentrics"
        | "ray_query_committed_instance_custom_index"
        | "ray_query_committed_primitive_id"
        | "ray_query_confirm"
        | "ray_query_terminate" => {
            call.arity(args, 1)?;
            let query = query_arg(ck, ctx, call, &args[0])?;
            let (intrinsic, ty) = match name {
                "ray_query_proceed" => (Intrinsic::RayQueryProceed, Ty::Bool),
                "ray_query_committed_t" => (Intrinsic::RayQueryCommittedT, Ty::F32),
                "ray_query_committed_kind" => (Intrinsic::RayQueryCommittedKind, Ty::U32),
                "ray_query_candidate_kind" => (Intrinsic::RayQueryCandidateKind, Ty::U32),
                "ray_query_committed_barycentrics" => (
                    Intrinsic::RayQueryCommittedBarycentrics,
                    Ty::Vec(Scalar::F32, 2),
                ),
                "ray_query_committed_instance_custom_index" => {
                    (Intrinsic::RayQueryCommittedInstanceCustomIndex, Ty::U32)
                }
                "ray_query_committed_primitive_id" => {
                    (Intrinsic::RayQueryCommittedPrimitiveId, Ty::U32)
                }
                "ray_query_confirm" => (Intrinsic::RayQueryConfirm, Ty::Void),
                _ => (Intrinsic::RayQueryTerminate, Ty::Void),
            };
            plain(ExprKind::Intrinsic(intrinsic, vec![query]), ty)
        }
        _ => return Ok(None),
    };
    Ok(Some(expr))
}

fn query_arg(ck: &mut Checker, ctx: &mut FnCtx, call: &Call, arg: &ast::Expr) -> Result<Expr> {
    let query = ck.expr(ctx, arg, None)?;
    if query.ty != Ty::RayQuery || !matches!(query.kind, ExprKind::Local(_)) {
        return error(
            call.tok,
            format!("`{}` takes a `RayQuery` variable", call.name),
        );
    }
    Ok(query)
}
