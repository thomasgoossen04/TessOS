//! Generates the Rust items a `shader!` block expands to: the `ShaderModule` static and a
//! `#[repr(C)]` struct for every shader struct stored in a buffer or push constant, padded to the
//! exact offsets the SPIR-V uses. Compile-time assertions in the generated code check that the
//! Rust layout matches the shader layout. The runtime crate path is the placeholder `CRATE`,
//! which the macro replaces with the caller's `$crate`.

use std::fmt::Write;

use super::glsl::Glsl;
use super::ir::*;
use super::layout;
use super::spirv::{Emitted, ReflectKind};

pub(crate) const CRATE: &str = "__G1_GPU_CRATE__";

pub(crate) fn generate(program: &Program, emitted: &Emitted, glsl: &Glsl) -> String {
    let mut out = String::new();
    for id in buffer_structs(program) {
        write_struct(&mut out, program, id);
    }
    write_module(&mut out, program, emitted, glsl);
    out
}

/// Structs reachable from buffer, uniform and push-constant data, in declaration order.
fn buffer_structs(program: &Program) -> Vec<usize> {
    let mut wanted = vec![false; program.structs.len()];
    fn visit(program: &Program, ty: &Ty, wanted: &mut [bool]) {
        match ty {
            Ty::Array(element, _) | Ty::RuntimeArray(element) => visit(program, element, wanted),
            Ty::Struct(id) if !wanted[*id] => {
                wanted[*id] = true;
                for field in &program.structs[*id].fields {
                    visit(program, &field.ty, wanted);
                }
            }
            _ => {}
        }
    }
    for global in &program.globals {
        if matches!(
            global.kind,
            GlobalKind::Storage { .. } | GlobalKind::Uniform { .. } | GlobalKind::Push
        ) {
            visit(program, &global.ty, &mut wanted);
        }
    }
    (0..wanted.len()).filter(|id| wanted[*id]).collect()
}

fn scalar_name(scalar: Scalar) -> &'static str {
    match scalar {
        Scalar::F32 => "f32",
        Scalar::I32 => "i32",
        Scalar::U32 => "u32",
    }
}

/// The Rust type with the same size as the shader type has in memory. `in_array` widens `vec3`,
/// whose array stride is 16 bytes.
fn rust_type(program: &Program, ty: &Ty, in_array: bool) -> String {
    match ty {
        Ty::Bool => "u32".into(),
        Ty::I32 => "i32".into(),
        Ty::U32 => "u32".into(),
        Ty::F32 => "f32".into(),
        Ty::Vec(scalar, n) => {
            let n = if in_array && *n == 3 { 4 } else { *n };
            format!("[{}; {n}]", scalar_name(*scalar))
        }
        Ty::Mat(2) => "[[f32; 2]; 2]".into(),
        Ty::Mat(3) => "[[f32; 4]; 3]".into(),
        Ty::Mat(_) => "[[f32; 4]; 4]".into(),
        Ty::Array(element, count) => format!("[{}; {count}]", rust_type(program, element, true)),
        Ty::RuntimeArray(element) => format!("[{}; 0]", rust_type(program, element, true)),
        Ty::Struct(id) => program.structs[*id].name.clone(),
        _ => "()".into(),
    }
}

/// The alignment Rust gives the type: that of its scalar parts, or the declared one of a struct.
fn rust_align(program: &Program, ty: &Ty) -> u32 {
    match ty {
        Ty::Array(element, _) | Ty::RuntimeArray(element) => rust_align(program, element),
        Ty::Struct(id) => layout::struct_layout(program, *id).align,
        _ => 4,
    }
}

fn write_struct(out: &mut String, program: &Program, id: usize) {
    let info = &program.structs[id];
    let shader = layout::struct_layout(program, id);
    let vis = if info.public { "pub " } else { "" };
    let mut fields = String::new();
    let mut checks = String::new();
    let mut end = 0;
    let mut pads = 0;
    let pad_to = |fields: &mut String, from: u32, to: u32, pads: &mut u32| {
        if to > from {
            let _ = writeln!(fields, "    pub _pad{pads}: [u8; {}],", to - from);
            *pads += 1;
        }
    };
    for (index, field) in info.fields.iter().enumerate() {
        let offset = shader.offsets[index];
        debug_assert!(
            offset >= end
                && rust_align(program, &field.ty) <= layout::align_size(program, &field.ty).0
        );
        pad_to(&mut fields, end, offset, &mut pads);
        let _ = writeln!(
            fields,
            "    pub {}: {},",
            field.name,
            rust_type(program, &field.ty, false)
        );
        let _ = writeln!(
            checks,
            "    assert!(::core::mem::offset_of!({}, {}) == {offset});",
            info.name, field.name
        );
        end = offset + layout::align_size(program, &field.ty).1;
    }
    pad_to(&mut fields, end, shader.size, &mut pads);
    let _ = write!(
        out,
        "#[repr(C, align({align}))]\n#[derive(Clone, Copy)]\n{vis}struct {name} {{\n{fields}}}\n\
         unsafe impl {CRATE}::Pod for {name} {{}}\n\
         impl ::core::default::Default for {name} {{\n    fn default() -> Self {{\n        \
         unsafe {{ ::core::mem::zeroed() }}\n    }}\n}}\n\
         const _: () = {{\n    assert!(::core::mem::size_of::<{name}>() == {size});\n    \
         assert!(::core::mem::align_of::<{name}>() == {align});\n{checks}}};\n",
        align = shader.align,
        name = info.name,
        size = shader.size,
    );
}

fn stage_name(stage: Stage) -> &'static str {
    stage.rust_name()
}

fn write_module(out: &mut String, program: &Program, emitted: &Emitted, glsl: &Glsl) {
    let vis = if program.public { "pub " } else { "" };
    let mut bytes = String::new();
    for word in &emitted.words {
        for byte in word.to_le_bytes() {
            let _ = write!(bytes, "\\x{byte:02x}");
        }
    }
    let mut entries = String::new();
    for (entry, source) in emitted.entries.iter().zip(&glsl.entries) {
        let _ = write!(
            entries,
            "{CRATE}::EntryPoint {{ name: {:?}, stage: {CRATE}::Stage::{}, workgroup_size: {:?}, glsl: {:?} }},",
            entry.name,
            stage_name(entry.stage),
            entry.workgroup_size,
            source
        );
    }
    let mut bindings = String::new();
    for binding in &emitted.bindings {
        let kind = match binding.kind {
            ReflectKind::StorageBuffer { read_only } => {
                format!("StorageBuffer {{ read_only: {read_only} }}")
            }
            ReflectKind::UniformBuffer => "UniformBuffer".into(),
            ReflectKind::SampledTexture => "SampledTexture".into(),
            ReflectKind::Sampler => "Sampler".into(),
            ReflectKind::StorageTexture => "StorageTexture".into(),
            ReflectKind::AccelerationStructure => "AccelerationStructure".into(),
        };
        let _ = write!(
            bindings,
            "{CRATE}::BindingInfo {{ binding: {}, name: {:?}, kind: {CRATE}::BindingKind::{kind} }},",
            binding.binding, binding.name
        );
    }
    let mut units = String::new();
    for (texture, sampler) in &glsl.texture_units {
        let sampler = match sampler {
            Some(binding) => format!("::core::option::Option::Some({binding})"),
            None => "::core::option::Option::None".into(),
        };
        let _ = write!(
            units,
            "{CRATE}::TextureUnit {{ texture: {texture}, sampler: {sampler} }},"
        );
    }
    let _ = write!(
        out,
        "{vis}static {name}: {CRATE}::ShaderModule = {CRATE}::ShaderModule {{\n    name: {name:?},\n    \
         spirv: b\"{bytes}\",\n    entries: &[{entries}],\n    bindings: &[{bindings}],\n    \
         push_constant_size: {push},\n    texture_units: &[{units}],\n}};\n",
        name = program.name,
        push = emitted.push_size,
    );
}
