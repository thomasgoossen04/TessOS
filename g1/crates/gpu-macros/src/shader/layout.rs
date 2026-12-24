//! Memory layout of shader types in buffers and push constants: std430 (the layout GLSL gives
//! `buffer` blocks), which Vulkan also accepts for uniform buffers through
//! `uniformBufferStandardLayout`. The emitter decorates SPIR-V with these offsets, and the Rust
//! struct generator pads its structs to the same ones.

use super::ir::*;

pub(crate) fn round_up(value: u32, align: u32) -> u32 {
    value.div_ceil(align) * align
}

/// `(alignment, size)` in bytes. A runtime array has size 0.
pub(crate) fn align_size(program: &Program, ty: &Ty) -> (u32, u32) {
    match ty {
        Ty::Bool | Ty::I32 | Ty::U32 | Ty::F32 => (4, 4),
        Ty::Vec(_, 2) => (8, 8),
        Ty::Vec(_, 3) => (16, 12),
        Ty::Vec(_, _) => (16, 16),
        Ty::Mat(n) => {
            let (align, stride) = matrix_column(*n);
            (align, stride * u32::from(*n))
        }
        Ty::Array(element, count) => {
            let (align, _) = align_size(program, element);
            (align, array_stride(program, element) * count)
        }
        Ty::RuntimeArray(element) => (align_size(program, element).0, 0),
        Ty::Struct(id) => {
            let layout = struct_layout(program, *id);
            (layout.align, layout.size)
        }
        Ty::Void
        | Ty::Texture2D
        | Ty::Sampler
        | Ty::StorageTexture(_)
        | Ty::Accel
        | Ty::RayQuery => (1, 0),
    }
}

/// `(alignment, stride)` of one matrix column.
pub(crate) fn matrix_column(columns: u8) -> (u32, u32) {
    match columns {
        2 => (8, 8),
        _ => (16, 16),
    }
}

pub(crate) fn array_stride(program: &Program, element: &Ty) -> u32 {
    let (align, size) = align_size(program, element);
    round_up(size, align)
}

pub(crate) struct StructLayout {
    pub offsets: Vec<u32>,
    pub align: u32,
    pub size: u32,
}

pub(crate) fn struct_layout(program: &Program, id: usize) -> StructLayout {
    let mut offsets = Vec::new();
    let mut offset = 0;
    let mut align = 1;
    for field in &program.structs[id].fields {
        let (field_align, size) = align_size(program, &field.ty);
        offset = round_up(offset, field_align);
        offsets.push(offset);
        offset += size;
        align = align.max(field_align);
    }
    StructLayout {
        offsets,
        align,
        size: round_up(offset, align),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn program(structs: Vec<StructInfo>) -> Program {
        Program {
            name: "T".into(),
            public: false,
            structs,
            globals: Vec::new(),
            functions: Vec::new(),
        }
    }

    fn field(name: &str, ty: Ty) -> FieldInfo {
        FieldInfo {
            name: name.into(),
            ty,
            location: None,
            builtin: None,
        }
    }

    #[test]
    fn vec3_followed_by_a_scalar_packs_into_its_tail() {
        let p = program(vec![StructInfo {
            name: "S".into(),
            public: false,
            fields: vec![
                field("a", Ty::F32),
                field("b", Ty::Vec(Scalar::F32, 3)),
                field("c", Ty::F32),
            ],
        }]);
        let layout = struct_layout(&p, 0);
        assert_eq!(layout.offsets, [0, 16, 28]);
        assert_eq!((layout.align, layout.size), (16, 32));
    }

    #[test]
    fn arrays_use_the_element_alignment_as_stride() {
        let p = program(Vec::new());
        assert_eq!(array_stride(&p, &Ty::F32), 4);
        assert_eq!(array_stride(&p, &Ty::Vec(Scalar::F32, 3)), 16);
        assert_eq!(
            align_size(&p, &Ty::Array(Box::new(Ty::Vec(Scalar::F32, 2)), 3)),
            (8, 24)
        );
        assert_eq!(align_size(&p, &Ty::Mat(3)), (16, 48));
        assert_eq!(align_size(&p, &Ty::Mat(2)), (8, 16));
    }

    #[test]
    fn nested_structs_align_to_their_largest_member() {
        let p = program(vec![
            StructInfo {
                name: "Inner".into(),
                public: false,
                fields: vec![field("v", Ty::Vec(Scalar::F32, 4)), field("s", Ty::F32)],
            },
            StructInfo {
                name: "Outer".into(),
                public: false,
                fields: vec![field("a", Ty::F32), field("i", Ty::Struct(0))],
            },
        ]);
        let outer = struct_layout(&p, 1);
        assert_eq!(outer.offsets, [0, 16]);
        assert_eq!(outer.size, 48);
    }
}
