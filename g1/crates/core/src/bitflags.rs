//! `bitflags!`: a struct of named bit flags over an unsigned integer, with set operations and a
//! readable `Debug`. The value can only hold bits of declared flags.

/// Declares a set of bit flags. See `docs/core/bitflags.md`.
///
/// ```
/// g1_core::bitflags! {
///     pub struct Access: u8 {
///         const READ = 1 << 0;
///         const WRITE = 1 << 1;
///         const EXECUTE = 1 << 2;
///     }
/// }
///
/// let mut access = Access::READ | Access::WRITE;
/// assert!(access.contains(Access::READ));
/// access.remove(Access::WRITE);
/// assert_eq!(access, Access::READ);
/// assert_eq!(format!("{:?}", Access::all()), "Access(READ | WRITE | EXECUTE)");
/// ```
#[macro_export]
macro_rules! bitflags {
    (
        $(#[$meta:meta])*
        $vis:vis struct $name:ident : $bits:ty {
            $(
                $(#[$flag_meta:meta])*
                const $flag:ident = $value:expr;
            )*
        }
    ) => {
        $(#[$meta])*
        #[derive(Clone, Copy, PartialEq, Eq, Hash, Default)]
        $vis struct $name($bits);

        #[allow(dead_code)]
        impl $name {
            $(
                $(#[$flag_meta])*
                $vis const $flag: Self = Self($value);
            )*

            const __G1_FLAGS: &[(&'static str, Self)] = &[$((::core::stringify!($flag), Self::$flag)),*];

            $vis const fn empty() -> Self {
                Self(0)
            }

            $vis const fn all() -> Self {
                Self(0 $(| $value)*)
            }

            $vis const fn bits(self) -> $bits {
                self.0
            }

            /// `None` if `bits` has a bit that no flag declares.
            $vis const fn from_bits(bits: $bits) -> ::core::option::Option<Self> {
                if bits & !Self::all().0 == 0 {
                    ::core::option::Option::Some(Self(bits))
                } else {
                    ::core::option::Option::None
                }
            }

            /// Keeps only the bits of declared flags.
            $vis const fn from_bits_truncate(bits: $bits) -> Self {
                Self(bits & Self::all().0)
            }

            $vis const fn is_empty(self) -> bool {
                self.0 == 0
            }

            /// Whether every flag of `other` is set.
            $vis const fn contains(self, other: Self) -> bool {
                self.0 & other.0 == other.0
            }

            /// Whether any flag of `other` is set.
            $vis const fn intersects(self, other: Self) -> bool {
                self.0 & other.0 != 0
            }

            $vis fn insert(&mut self, other: Self) {
                self.0 |= other.0;
            }

            $vis fn remove(&mut self, other: Self) {
                self.0 &= !other.0;
            }

            $vis fn toggle(&mut self, other: Self) {
                self.0 ^= other.0;
            }

            /// Inserts `other` if `on`, removes it otherwise.
            $vis fn set(&mut self, other: Self, on: bool) {
                if on {
                    self.insert(other);
                } else {
                    self.remove(other);
                }
            }
        }

        impl ::core::ops::BitOr for $name {
            type Output = Self;
            fn bitor(self, other: Self) -> Self {
                Self(self.0 | other.0)
            }
        }

        impl ::core::ops::BitOrAssign for $name {
            fn bitor_assign(&mut self, other: Self) {
                self.0 |= other.0;
            }
        }

        impl ::core::ops::BitAnd for $name {
            type Output = Self;
            fn bitand(self, other: Self) -> Self {
                Self(self.0 & other.0)
            }
        }

        impl ::core::ops::BitAndAssign for $name {
            fn bitand_assign(&mut self, other: Self) {
                self.0 &= other.0;
            }
        }

        impl ::core::ops::BitXor for $name {
            type Output = Self;
            fn bitxor(self, other: Self) -> Self {
                Self(self.0 ^ other.0)
            }
        }

        impl ::core::ops::BitXorAssign for $name {
            fn bitxor_assign(&mut self, other: Self) {
                self.0 ^= other.0;
            }
        }

        impl ::core::ops::Sub for $name {
            type Output = Self;
            fn sub(self, other: Self) -> Self {
                Self(self.0 & !other.0)
            }
        }

        impl ::core::ops::SubAssign for $name {
            fn sub_assign(&mut self, other: Self) {
                self.0 &= !other.0;
            }
        }

        impl ::core::ops::Not for $name {
            type Output = Self;
            fn not(self) -> Self {
                Self(!self.0 & Self::all().0)
            }
        }

        impl ::core::fmt::Debug for $name {
            fn fmt(&self, f: &mut ::core::fmt::Formatter<'_>) -> ::core::fmt::Result {
                f.write_str(::core::concat!(::core::stringify!($name), "("))?;
                let mut first = true;
                for &(name, flag) in Self::__G1_FLAGS {
                    if flag.0 != 0 && self.contains(flag) {
                        if !first {
                            f.write_str(" | ")?;
                        }
                        f.write_str(name)?;
                        first = false;
                    }
                }
                if first {
                    f.write_str("empty")?;
                }
                f.write_str(")")
            }
        }
    };
}

#[cfg(test)]
mod tests {
    crate::bitflags! {
        struct Dirs: u8 {
            const UP = 1;
            const DOWN = 2;
            const LEFT = 4;
            const RIGHT = 8;
            const VERTICAL = Self::UP.bits() | Self::DOWN.bits();
        }
    }

    #[test]
    fn set_operations() {
        let mut d = Dirs::UP | Dirs::LEFT;
        assert!(d.contains(Dirs::UP));
        assert!(!d.contains(Dirs::VERTICAL));
        assert!(d.intersects(Dirs::VERTICAL));
        d.insert(Dirs::DOWN);
        assert!(d.contains(Dirs::VERTICAL));
        d.set(Dirs::LEFT, false);
        d.toggle(Dirs::RIGHT);
        assert_eq!(d, Dirs::VERTICAL | Dirs::RIGHT);
        assert_eq!(d - Dirs::UP, Dirs::DOWN | Dirs::RIGHT);
        assert_eq!(d & Dirs::UP, Dirs::UP);
        assert_eq!(d ^ Dirs::UP, Dirs::DOWN | Dirs::RIGHT);
    }

    #[test]
    fn only_declared_bits_are_kept() {
        assert_eq!(Dirs::all().bits(), 15);
        assert_eq!(Dirs::from_bits(16), None);
        assert_eq!(Dirs::from_bits_truncate(0xff), Dirs::all());
        assert_eq!(!Dirs::UP, Dirs::DOWN | Dirs::LEFT | Dirs::RIGHT);
        assert!(Dirs::default().is_empty());
    }

    #[test]
    fn debug_lists_the_flags() {
        assert_eq!(format!("{:?}", Dirs::UP | Dirs::RIGHT), "Dirs(UP | RIGHT)");
        assert_eq!(format!("{:?}", Dirs::empty()), "Dirs(empty)");
        assert_eq!(
            format!("{:?}", Dirs::VERTICAL),
            "Dirs(UP | DOWN | VERTICAL)"
        );
    }
}
