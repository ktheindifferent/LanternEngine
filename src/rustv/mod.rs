//! Lantern's RustV implementation. The generated module is private and
//! exposes only safe functions over values and borrowed slices.
mod generated {
    include!(concat!(env!("OUT_DIR"), "/lantern.rs"));
}

pub(crate) use generated::rustv::*;
mod bounds;
pub(crate) mod camera;
mod controller;
mod math;
pub(crate) mod pointer;
