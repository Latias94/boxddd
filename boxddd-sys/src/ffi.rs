#![allow(clippy::approx_constant)]
#![allow(clippy::doc_lazy_continuation)]
#![allow(clippy::missing_safety_doc)]
#![allow(clippy::ptr_offset_with_cast)]
#![allow(clippy::suspicious_doc_comments)]
#![allow(clippy::tabs_in_doc_comments)]
#![allow(clippy::too_many_arguments)]
#![allow(clippy::unreadable_literal)]
#![allow(clippy::useless_transmute)]
#![allow(rustdoc::bare_urls)]
#![allow(rustdoc::broken_intra_doc_links)]

#[cfg(all(feature = "double-precision", has_pregenerated, not(force_bindgen)))]
include!("bindings_pregenerated_double.rs");

#[cfg(all(
    not(feature = "double-precision"),
    has_pregenerated,
    not(force_bindgen)
))]
include!("bindings_pregenerated.rs");

#[cfg(any(force_bindgen, not(has_pregenerated)))]
include!(concat!(env!("OUT_DIR"), "/bindings.rs"));
