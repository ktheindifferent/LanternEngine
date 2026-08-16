#!/bin/sh
set -eu

compiler="${GLSLC:-glslc}"
validator="${SPIRV_VAL:-spirv-val}"
shader_dir="$(CDPATH= cd -- "$(dirname -- "$0")/../assets/shaders/spirv" && pwd)"

compile() {
    source="$1"
    output="$2"
    stage="$3"
    shift 3
    "$compiler" --target-env=vulkan1.0 -O -fshader-stage="$stage" "$@" "$shader_dir/$source" -o "$shader_dir/$output"
    "$validator" --target-env vulkan1.0 "$shader_dir/$output"
}

compile present.vert.glsl present.vert.spv vert
compile present.frag.glsl present.frag.spv frag
compile post.vert.glsl post.vert.spv vert
compile post.frag.glsl post.frag.spv frag
compile shadow.vert.glsl shadow.vert.spv vert
compile shadow_instanced.vert.glsl shadow_instanced.vert.spv vert
compile shadow.frag.glsl shadow.frag.spv frag
compile scene.vert.glsl scene.vert.spv vert
compile scene_instanced.vert.glsl scene_instanced.vert.spv vert
compile scene.frag.glsl scene.frag.spv frag
compile scene.frag.glsl scene_shadow.frag.spv frag -DLANTERN_SHADOWS
compile scene.frag.glsl model.frag.spv frag -DLANTERN_MODEL
compile scene.frag.glsl model_shadow.frag.spv frag -DLANTERN_MODEL -DLANTERN_SHADOWS
compile model.vert.glsl model.vert.spv vert
compile model.vert.glsl model_shadow.vert.spv vert -DLANTERN_SHADOW_PASS
