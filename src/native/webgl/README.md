# WebGL rendering

[camera.rv](camera.rv) supplies transforms, [primitive.rv](primitive.rv) and [model.rv](model.rv) submit geometry and [stream.rv](stream.rv) handles updates. [recovery.rv](recovery.rv) handles context recovery. Exercise the [browser tests](../../../tests/README.md) after changing resource lifetime.

[gles.rv](gles.rv) declares the Emscripten GLES 3 interface. Keep context-owned handles on the canvas thread and forget them together at context loss. Pixel transfers use client memory with packed RGBA rows. Indexed draws use byte offsets into the bound buffer. See [browser checks](../../../docs/rustv.md#keep-webgl-input-responsive).

[Back to src/native](../README.md)
