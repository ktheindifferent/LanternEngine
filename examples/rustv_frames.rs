//! Emit exact pixels after each operation so check-rustv.sh can detect
//! changes even if a later pass would have hidden the first difference.
include!(concat!(
    env!("OUT_DIR"),
    "/lowered/examples/rustv_frames.rs"
));
