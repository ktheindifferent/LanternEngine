//! Paired with scripts/check-rustv.sh. Compare the public APIs of both
//! engines without a window, GPU, network or game assets.
include!(concat!(env!("OUT_DIR"), "/lowered/examples/rustv_trace.rs"));
