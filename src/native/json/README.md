# Game packets

[Public JSON types](../json.rv) serve native games and the offline scene importer.
[Read a position message](../../../docs/json.md) for a typed round trip.

- [read.rv](read.rv) validates the document with [portable packet kernels](../../rustv/packet.rv), builds a tree and checks application types.
- [access.rv](access.rv) implements borrowed paths, scalar checks and explicit mutation.
- [write.rv](write.rv) limits size, depth and tokens and rolls back failed writes.
- [decimal.rv](decimal.rv) formats finite coordinates with stable decimal ties and exponent windows.
- [tests.rv](tests.rv) exercises decoded keys, Unicode, numbers, shape and failure boundaries.

With a configured SDK run `cargo test --locked --lib json::tests`. Repeat with
`--no-default-features` to check the minimal player.

[Back to engine modules](../README.md)
