# Game storage

[sdl.rv](sdl.rv) provides the platform implementation for [storage.rv](../storage.rv). The browser bridge lives in [browser_storage.js](../../browser_storage.js). The [storage example](../examples/storage_demo.rv) exercises the public API.

[private.rv](private.rv) adds bounded per-user records and replacement writes to `FileStorage`. Read [the storage guarantees and limitations](../../../docs/rustv.md#store-a-private-file) before choosing a root.

[Back to src/native](../README.md)
