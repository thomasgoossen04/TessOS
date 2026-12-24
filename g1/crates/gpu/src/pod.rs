//! `Pod`: plain data that can be copied to and from GPU memory as bytes.

/// # Safety
/// The type has no padding bytes, no pointers and no invalid bit patterns, so every byte sequence
/// of its size is a valid value. Types made by `shader!` have explicit padding fields and qualify.
pub unsafe trait Pod: Copy + 'static {}

macro_rules! impl_pod {
    ($($ty:ty),*) => { $(unsafe impl Pod for $ty {})* };
}

impl_pod!(u8, i8, u16, i16, u32, i32, u64, i64, f32, f64);

unsafe impl<T: Pod, const N: usize> Pod for [T; N] {}

pub fn bytes_of<T: Pod>(value: &T) -> &[u8] {
    cast_slice(std::slice::from_ref(value))
}

pub fn cast_slice<T: Pod>(values: &[T]) -> &[u8] {
    // SAFETY: `Pod` guarantees every byte of `T` is initialized, and a `u8` slice has alignment 1.
    unsafe { std::slice::from_raw_parts(values.as_ptr().cast(), std::mem::size_of_val(values)) }
}

pub fn cast_slice_mut<T: Pod>(values: &mut [T]) -> &mut [u8] {
    // SAFETY: as in `cast_slice`; every byte pattern is a valid `T`, so writes through the bytes
    // cannot break an invariant.
    unsafe {
        std::slice::from_raw_parts_mut(values.as_mut_ptr().cast(), std::mem::size_of_val(values))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn casts_slices_to_bytes_and_back() {
        let mut values = [1u32, 2, 3];
        assert_eq!(cast_slice(&values).len(), 12);
        cast_slice_mut(&mut values)[0] = 9;
        assert_eq!(values[0], 9);
        assert_eq!(bytes_of(&1.0f32), &1.0f32.to_ne_bytes());
    }
}
