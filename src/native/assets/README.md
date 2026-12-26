# Texture decoding and queues

[embedded.rv](embedded.rv) loads packaged pixels through SDL. [png.rv](png.rv) checks dimensions and reserves workspace for the [portable PNG codec](../../rustv/png.rv). With `gltf-import` it also bounds JPEG and WebP buffers for [image import](../../rustv/image_import.rv). [queue.rv](queue.rv) schedules asset work. The [public asset API](../assets.rv) owns the load limits.

[Back to src/native](../README.md)
