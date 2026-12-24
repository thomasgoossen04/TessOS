//! The typed intermediate representation the checker produces and the emitters consume. Every
//! expression carries its type; names are resolved to ids; operators and intrinsics are resolved.
//! A new target (MSL, HLSL, GLSL) is a new emitter over this tree.

pub(crate) use super::ast::{BinOp, UnOp};

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub(crate) enum Scalar {
    F32,
    I32,
    U32,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub(crate) enum ImageFormat {
    Rgba8,
    Rgba16f,
    Rgba32f,
    R32f,
    R32u,
    Rg32f,
}

#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub(crate) enum Ty {
    Void,
    Bool,
    I32,
    U32,
    F32,
    Vec(Scalar, u8),
    /// Square float matrix with `n` columns of `vecn`.
    Mat(u8),
    Array(Box<Ty>, u32),
    RuntimeArray(Box<Ty>),
    Struct(usize),
    Texture2D,
    Sampler,
    StorageTexture(ImageFormat),
    Accel,
    RayQuery,
}

impl Ty {
    pub(crate) fn scalar(&self) -> Option<Scalar> {
        match self {
            Ty::F32 => Some(Scalar::F32),
            Ty::I32 => Some(Scalar::I32),
            Ty::U32 => Some(Scalar::U32),
            Ty::Vec(scalar, _) => Some(*scalar),
            _ => None,
        }
    }

    pub(crate) fn from_scalar(scalar: Scalar) -> Ty {
        match scalar {
            Scalar::F32 => Ty::F32,
            Scalar::I32 => Ty::I32,
            Scalar::U32 => Ty::U32,
        }
    }

    pub(crate) fn components(&self) -> u8 {
        match self {
            Ty::Vec(_, n) => *n,
            _ => 1,
        }
    }

    pub(crate) fn is_numeric_scalar(&self) -> bool {
        matches!(self, Ty::F32 | Ty::I32 | Ty::U32)
    }

    pub(crate) fn is_int_like(&self) -> bool {
        matches!(self.scalar(), Some(Scalar::I32 | Scalar::U32))
    }

    pub(crate) fn is_float_like(&self) -> bool {
        matches!(self.scalar(), Some(Scalar::F32))
    }

    pub(crate) fn is_vector(&self) -> bool {
        matches!(self, Ty::Vec(..))
    }

    pub(crate) fn is_opaque(&self) -> bool {
        matches!(
            self,
            Ty::Texture2D | Ty::Sampler | Ty::StorageTexture(_) | Ty::Accel | Ty::RayQuery
        )
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub(crate) enum Builtin {
    Position,
    FragDepth,
    FragCoord,
    GlobalInvocationId,
    LocalInvocationId,
    WorkgroupId,
    NumWorkgroups,
    LocalInvocationIndex,
    VertexIndex,
    InstanceIndex,
    FrontFacing,
    LaunchId,
    LaunchSize,
    WorldRayOrigin,
    WorldRayDirection,
    ObjectRayOrigin,
    ObjectRayDirection,
    RayTMin,
    RayTMax,
    InstanceCustomIndex,
    InstanceId,
    PrimitiveId,
    GeometryIndex,
    HitKind,
    IncomingRayFlags,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Stage {
    Vertex,
    Fragment,
    Compute,
    RayGeneration,
    Miss,
    ClosestHit,
    AnyHit,
    Intersection,
}

impl Stage {
    pub(crate) fn rust_name(self) -> &'static str {
        match self {
            Stage::Vertex => "Vertex",
            Stage::Fragment => "Fragment",
            Stage::Compute => "Compute",
            Stage::RayGeneration => "RayGeneration",
            Stage::Miss => "Miss",
            Stage::ClosestHit => "ClosestHit",
            Stage::AnyHit => "AnyHit",
            Stage::Intersection => "Intersection",
        }
    }

    pub(crate) fn is_ray_tracing(self) -> bool {
        !matches!(self, Stage::Vertex | Stage::Fragment | Stage::Compute)
    }
}

#[derive(Debug, Clone)]
pub(crate) struct FieldInfo {
    pub name: String,
    pub ty: Ty,
    pub location: Option<u32>,
    pub builtin: Option<Builtin>,
}

#[derive(Debug, Clone)]
pub(crate) struct StructInfo {
    pub name: String,
    pub public: bool,
    pub fields: Vec<FieldInfo>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum GlobalKind {
    Storage { binding: u32, read_only: bool },
    Uniform { binding: u32 },
    Push,
    Workgroup,
    Texture { binding: u32 },
    Sampler { binding: u32 },
    StorageTexture { binding: u32, format: ImageFormat },
    Accel { binding: u32 },
    Payload { location: u32 },
    IncomingPayload { location: u32 },
    HitAttribute,
}

#[derive(Debug, Clone)]
pub(crate) struct Global {
    pub name: String,
    pub ty: Ty,
    pub kind: GlobalKind,
}

pub(crate) type LocalId = usize;
pub(crate) type GlobalId = usize;
pub(crate) type FnId = usize;

#[derive(Debug, Clone)]
pub(crate) struct Local {
    pub name: String,
    pub ty: Ty,
    pub mutable: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum IoBinding {
    Location(u32),
    Builtin(Builtin),
}

/// One shader input or output variable and the member path inside the parameter or return value
/// it carries (empty for the whole value).
#[derive(Debug, Clone)]
pub(crate) struct IoVar {
    pub path: Vec<u32>,
    pub ty: Ty,
    pub binding: IoBinding,
}

#[derive(Debug, Clone)]
pub(crate) struct EntryParam {
    pub local: LocalId,
    pub vars: Vec<IoVar>,
}

#[derive(Debug, Clone)]
pub(crate) struct EntryInfo {
    pub stage: Stage,
    pub workgroup_size: [u32; 3],
    pub params: Vec<EntryParam>,
    pub outputs: Vec<IoVar>,
}

#[derive(Debug, Clone)]
pub(crate) struct Function {
    pub name: String,
    pub params: Vec<LocalId>,
    pub ret: Ty,
    pub locals: Vec<Local>,
    pub body: Block,
    pub entry: Option<EntryInfo>,
}

#[derive(Debug, Clone)]
pub(crate) struct Block {
    pub stmts: Vec<Stmt>,
    pub tail: Option<Box<Expr>>,
}

#[derive(Debug, Clone)]
pub(crate) enum Stmt {
    Let(LocalId, Expr),
    Assign(Expr, Expr),
    Expr(Expr),
    If(Expr, Block, Option<Block>),
    While(Expr, Block),
    Loop(Block),
    For {
        var: LocalId,
        from: Expr,
        to: Expr,
        inclusive: bool,
        body: Block,
    },
    Break,
    Continue,
    Return(Option<Expr>),
    Discard,
}

#[derive(Debug, Clone)]
pub(crate) struct Expr {
    pub kind: ExprKind,
    pub ty: Ty,
    /// An unsuffixed integer literal that can still become `u32`.
    pub flexible: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum StdOp {
    Abs,
    Sign,
    Floor,
    Ceil,
    Round,
    Trunc,
    Fract,
    Sqrt,
    InverseSqrt,
    Sin,
    Cos,
    Tan,
    Asin,
    Acos,
    Atan,
    Atan2,
    Exp,
    Exp2,
    Log,
    Log2,
    Pow,
    Min,
    Max,
    Clamp,
    Mix,
    Step,
    SmoothStep,
    Fma,
    Length,
    Distance,
    Cross,
    Normalize,
    Reflect,
    Determinant,
    Inverse,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum AtomicOp {
    Add,
    Min,
    Max,
    And,
    Or,
    Xor,
    Exchange,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Intrinsic {
    Std(StdOp),
    Dot,
    Transpose,
    Select,
    BitsToFloat,
    FloatToBits,
    ArrayLen,
    Sample,
    SampleLod,
    Texel,
    TextureSize,
    ImageLoad,
    ImageStore,
    ImageSize,
    Atomic(AtomicOp),
    WorkgroupBarrier,
    StorageBarrier,
    Builtin(Builtin),
    TraceRay,
    ReportIntersection,
    IgnoreIntersection,
    TerminateRay,
    RayQueryInit,
    RayQueryProceed,
    RayQueryCommittedT,
    RayQueryCommittedKind,
    RayQueryCandidateKind,
    RayQueryCommittedBarycentrics,
    RayQueryCommittedInstanceCustomIndex,
    RayQueryCommittedPrimitiveId,
    RayQueryConfirm,
    RayQueryTerminate,
}

#[derive(Debug, Clone)]
pub(crate) enum ExprKind {
    Bool(bool),
    I32(i32),
    U32(u32),
    F32(f32),
    Local(LocalId),
    Global(GlobalId),
    Field(Box<Expr>, u32),
    Index(Box<Expr>, Box<Expr>),
    Swizzle(Box<Expr>, Vec<u8>),
    Unary(UnOp, Box<Expr>),
    Binary(BinOp, Box<Expr>, Box<Expr>),
    /// Builds a vector, matrix or struct from parts, or splats one scalar over a vector.
    Construct(Vec<Expr>),
    Cast(Box<Expr>),
    Call(FnId, Vec<Expr>),
    Intrinsic(Intrinsic, Vec<Expr>),
    If(Box<Expr>, Block, Block),
    Block(Block),
}

#[derive(Debug)]
pub(crate) struct Program {
    pub name: String,
    pub public: bool,
    pub structs: Vec<StructInfo>,
    pub globals: Vec<Global>,
    pub functions: Vec<Function>,
}
