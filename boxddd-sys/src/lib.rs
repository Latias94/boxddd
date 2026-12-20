#![allow(non_camel_case_types)]
#![allow(non_snake_case)]
#![allow(non_upper_case_globals)]

/// Whether `boxddd-sys` was compiled with the `double-precision` feature (`BOX3D_DOUBLE_PRECISION`).
pub const COMPILED_DOUBLE_PRECISION: bool = cfg!(feature = "double-precision");

/// Whether `boxddd-sys` was compiled with the `validate` feature (`BOX3D_VALIDATE` without `NDEBUG`).
pub const COMPILED_VALIDATION_ENABLED: bool = cfg!(feature = "validate");

/// Whether `boxddd-sys` was compiled with the `disable-simd` feature (`BOX3D_DISABLE_SIMD`).
pub const COMPILED_SIMD_DISABLED: bool = cfg!(feature = "disable-simd");

pub mod ffi;
