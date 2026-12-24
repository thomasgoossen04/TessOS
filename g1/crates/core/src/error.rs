//! `error!`: declares an error enum together with the message of each variant, and generates
//! `Debug`, `Display`, `std::error::Error` and, for variants that wrap another error, `From`. A
//! `macro_rules!` muncher: each variant is parsed in turn into three lists (declarations, display
//! arms, wrapped sources) that the last rule turns into items. Display arms bind the user's own
//! field tokens, so the message's `{field}` captures resolve to them.

/// Declares an error enum with a message per variant. See `docs/core/errors.md`.
///
/// ```
/// g1_core::error! {
///     /// What can go wrong while loading a config.
///     pub enum ConfigError {
///         /// The file can't be read.
///         Io { source: std::io::Error } => "can't read the config: {source}",
///         Syntax { line: u32 } => "config syntax error on line {line}",
///         Empty => "the config is empty",
///     }
/// }
///
/// fn load() -> Result<String, ConfigError> {
///     let text = std::fs::read_to_string("/does/not/exist")?;
///     if text.is_empty() {
///         return Err(ConfigError::Empty);
///     }
///     Ok(text)
/// }
///
/// let error = load().unwrap_err();
/// assert!(error.to_string().starts_with("can't read the config: "));
/// assert!(std::error::Error::source(&error).is_some());
/// assert_eq!(ConfigError::Syntax { line: 3 }.to_string(), "config syntax error on line 3");
/// ```
///
/// Tuple variants are not accepted; name the fields:
///
/// ```compile_fail
/// g1_core::error! {
///     pub enum E {
///         Io(std::io::Error) => "io: {0}",
///     }
/// }
/// ```
#[macro_export]
macro_rules! error {
    (
        $(#[$meta:meta])*
        $vis:vis enum $name:ident {
            $($variants:tt)*
        }
    ) => {
        $crate::error!(@munch ($(#[$meta])* $vis $name) [] [] [] $($variants)*);
    };

    (@munch $head:tt [$($decl:tt)*] [$($disp:tt)*] [$($src:tt)*]
        $(#[$vm:meta])* $variant:ident => $msg:literal $(, $($rest:tt)*)?
    ) => {
        $crate::error!(@munch $head
            [$($decl)* $(#[$vm])* $variant,]
            [$($disp)* (Self::$variant) $msg]
            [$($src)*]
            $($($rest)*)?
        );
    };

    (@munch $head:tt [$($decl:tt)*] [$($disp:tt)*] [$($src:tt)*]
        $(#[$vm:meta])* $variant:ident { $($field:ident : $fty:ty),* $(,)? } => $msg:literal
        $(, $($rest:tt)*)?
    ) => {
        $crate::error!(@classify $head
            [$($decl)* $(#[$vm])* $variant { $($field: $fty),* },]
            [$($disp)* (Self::$variant { $($field),* }) $msg]
            [$($src)*]
            ($variant) ($($field : $fty),*)
            $($($rest)*)?
        );
    };

    (@classify $head:tt $decl:tt $disp:tt [$($src:tt)*]
        ($variant:ident) (source : $ty:ty) $($rest:tt)*
    ) => {
        $crate::error!(@munch $head $decl $disp [$($src)* ($variant $ty)] $($rest)*);
    };

    (@classify $head:tt $decl:tt $disp:tt $src:tt ($variant:ident) ($($fields:tt)*) $($rest:tt)*) => {
        $crate::error!(@munch $head $decl $disp $src $($rest)*);
    };

    (@munch $head:tt $decl:tt $disp:tt $src:tt
        $(#[$vm:meta])* $variant:ident ( $($fields:tt)* ) $($rest:tt)*
    ) => {
        ::core::compile_error!(::core::concat!(
            "error!: name the fields of `", ::core::stringify!($variant),
            "`, as in `", ::core::stringify!($variant), " { source: std::io::Error } => \"...\"`"
        ));
    };

    (@munch $head:tt $decl:tt $disp:tt $src:tt $($rest:tt)+) => {
        ::core::compile_error!(
            "error!: expected `Variant => \"message\"` or `Variant { field: Type } => \"message\"`"
        );
    };

    (@munch ($(#[$meta:meta])* $vis:vis $name:ident)
        [$($decl:tt)*]
        [$(($($pat:tt)*) $msg:literal)*]
        [$(($svariant:ident $sty:ty))*]
    ) => {
        $(#[$meta])*
        #[derive(Debug)]
        $vis enum $name {
            $($decl)*
        }

        impl ::core::fmt::Display for $name {
            fn fmt(&self, __g1_f: &mut ::core::fmt::Formatter<'_>) -> ::core::fmt::Result {
                match self {
                    $(
                        #[allow(unused_variables)]
                        $($pat)* => ::core::write!(__g1_f, $msg),
                    )*
                }
            }
        }

        impl ::std::error::Error for $name {
            fn source(&self) -> ::core::option::Option<&(dyn ::std::error::Error + 'static)> {
                $(
                    if let Self::$svariant { source } = self {
                        return ::core::option::Option::Some(source);
                    }
                )*
                ::core::option::Option::None
            }
        }

        $(
            impl ::core::convert::From<$sty> for $name {
                fn from(source: $sty) -> Self {
                    Self::$svariant { source }
                }
            }
        )*
    };
}

#[cfg(test)]
mod tests {
    use std::error::Error as _;

    crate::error! {
        #[derive(PartialEq)]
        enum Simple {
            A => "plain a",
            B { n: u32, unused: bool } => "b with {n}",
        }
    }

    crate::error! {
        pub(crate) enum Wrapper {
            Fmt { source: std::fmt::Error } => "formatting failed: {source}",
            Parse { source: std::num::ParseIntError } => "not a number: {source}",
            Other => "something else"
        }
    }

    #[test]
    fn messages_use_the_fields() {
        assert_eq!(Simple::A.to_string(), "plain a");
        let b = Simple::B {
            n: 7,
            unused: false,
        };
        assert_eq!(b.to_string(), "b with 7");
        assert!(b.source().is_none());
    }

    #[test]
    fn extra_attributes_are_kept() {
        assert_eq!(Simple::A, Simple::A);
    }

    #[test]
    fn source_variants_convert_and_chain() {
        fn parse(s: &str) -> Result<u32, Wrapper> {
            Ok(s.parse::<u32>()?)
        }
        let error = parse("x").expect_err("x is not a number");
        assert!(error.to_string().starts_with("not a number: "));
        assert!(error.source().is_some());
        assert!(Wrapper::from(std::fmt::Error).source().is_some());
        assert!(Wrapper::Other.source().is_none());
    }
}
