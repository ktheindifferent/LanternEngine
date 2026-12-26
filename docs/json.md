# Game messages and saves

Use `lantern_engine::json` from a native RustV game. Both the player and the
authoring build include the same reader and writer. They use the RustV SDK
scanner and need no serialization package or code generator.

## A position message

Suppose a server sends a player ID and a pair of coordinates. A player
between levels has an explicit `null` location. The ID can use all 64 bits.
The receiver rejects missing fields and arrays with the wrong length. This
version accepts unknown fields so a newer sender can add metadata.

```rustv
use rust native;
use lantern_engine::json::{self, Decode, Encode, Encoder, Error, Value, take};

struct Position {
    int id,
    option<[f32; 2]> location,
}

impl Encode for Position {
    /// Write fields in the order used by saved recordings.
    fn encode(&self, Encoder<'_> slot) -> result<(), Error> {
        slot.object(|out| {
            out.field("id", &self.id)?;
            out.field("location", &self.location)
        })
    }
}

impl Decode for Position {
    /// Move the received values into the record after type checks.
    fn decode(Value value) -> result<Self, Error> {
        let mut fields = value.into_fields()?;
        ok(Self {
            id: take(&mut fields, "id")?,
            location: take(&mut fields, "location")?,
        })
    }
}

/// Round-trip an identifier beyond the exact range of a double.
fn main() -> result<(), Error> {
    let message = Position { id: 9007199254740993, location: some([2.5, -7.0]) };
    let bytes = json::to_vec(&message)?;
    let restored = json::from_slice::<Position>(&bytes)?;
    assert_eq!(restored.id, message.id);
    assert_eq!(restored.location, message.location);
    ok(())
}
```

A browser that converts every number to a JavaScript `Number` can round
this ID. Keep identifiers in RustV or agree on a string representation
before forwarding them to such a client.

## Choose a representation

| Task | API and behavior |
| --- | --- |
| Read UTF-8 or bytes | `from_str::<T>` and `from_slice::<T>` require one complete document. |
| Inspect a tree | `Value::get` distinguishes missing keys and indices from JSON null. Reading `value["items"][0]` returns `Value::Null` on a missing step. |
| Inspect scalar types | `is_null`, `as_bool`, `as_str`, `as_i64`, `as_u64` and `as_f64` do no string coercion. |
| Inspect containers | `as_array`, `as_object` and their `_mut` variants return options. Use them before editing untrusted paths. Mutable indexing can panic on a wrong type or an out-of-bounds index. |
| Require fields | `into_fields` consumes an object. `take` removes one field and calls `Decode`. Check for leftovers to enforce a closed schema. Use `Error::new` with a static reason for domain checks. |
| Write a record | `Encoder::object` passes an `Object` to the closure. Each `field` writes one unique name. Omit optional fields explicitly when absent and null have different meanings. |
| Write other values | `Encoder::array` consumes an iterator, `emit` delegates to another encoder and `null` emits a null. Propagate every error. |
| Reuse a send buffer | `to_writer` appends one document to a byte list. A returned error restores the previous bytes. Add framing at the transport layer. |
| Export or inspect | `to_vec`, `to_string` and `to_string_pretty` produce UTF-8. `to_value` encodes and parses a checked tree. |

Built-in conversions include Booleans, signed and unsigned integers up to
64 bits, `f32`, `f64`, text, options, lists, fixed arrays, tuples with two
through six elements and sorted maps with text keys. Borrowed slices and
strings can also be written directly. Array lengths and integer ranges
are checked on read. Use an integer token for identifiers. Fractions,
exponents and negative zero stay floating point. Integer literals outside
the supported range can only be read as finite approximations.

Writing a single-precision coordinate directly emits its shortest decimal
representation. Building a tree with `to_value` stores the widened number,
so writing that tree can produce more digits. Both round-trip to the same
single-precision coordinate. Exact ties choose the even last digit.

## Set limits before accepting a packet

`MAX_BYTES` is 16 MiB per document. `MAX_TOKENS` is 1,048,576 including
containers, keys and values. Nesting is limited to 64 containers. A parsed
tree and its token table take additional memory. Bound the transport before
reading a body and choose smaller limits for small messages. For example,
`json::parse_bounded(bytes, 4096, 128)` returns a tree for a packet of at
most 4 KiB and 128 tokens. The offline scene importer uses an explicit
larger budget.

Duplicate decoded names, malformed UTF-8, broken surrogate pairs, trailing
documents, nonfinite numbers and mismatched record fields fail. A valid
document still needs application checks such as map bounds and ownership
before changing the simulation. The [packet tests](../src/native/json/tests.rv)
cover range, shape, escaping, size and failed write recovery.

[Back to engine guides](README.md)
