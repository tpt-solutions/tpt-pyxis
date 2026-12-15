# pyxis-compress

Zero-dependency compression for tpt-pyxis offline buffers. It is a greedy LZ77 with a 64 KiB
window, a CRC-32 check on the decoded data, and a caller-supplied output limit, so a hostile
buffer cannot expand without bound.

It is meant for repetitive telemetry, such as the JSON UTP lines a device stores while it has no
network. It is not a general-purpose compressor. For that, use a format with a well-tested
ecosystem, subject to the licence policy in [todo.md](../../todo.md).

> **Status:** Phase 0 and 1. Built and tested. Not yet wired into the mobile offline buffer,
> which has not been started. Not published (`publish = false`).

## Contents

- [Why this crate exists](#why-this-crate-exists)
- [API](#api)
- [Examples](#examples)
- [Format](#format)
- [Safety of decoding](#safety-of-decoding)
- [Performance](#performance)
- [Testing](#testing)
- [Limitations](#limitations)
- [Licence](#licence)

## Why this crate exists

The project does not take dependencies outside its licence policy, and a compressor in a
third-party crate would bring one in. This crate has no dependencies, and it contains no
`unsafe` code (`#![forbid(unsafe_code)]`). Its format is small enough to review in one sitting.

## API

| Item | Signature | Notes |
|---|---|---|
| `compress` | `fn compress(input: &[u8]) -> Vec<u8>` | Always succeeds. |
| `decompress` | `fn decompress(data: &[u8], max_output: usize) -> Result<Vec<u8>, Error>` | `max_output` is the largest decoded size the caller accepts. |
| `Error` | enum | `BadMagic`, `Truncated`, `BadDistance`, `OutputTooLarge`, `LengthMismatch`, `ChecksumMismatch`. Implements `Display` and `std::error::Error`. |

## Examples

### Round trip

```rust
use pyxis_compress::{compress, decompress};

fn main() {
    let data: &[u8] = b"{\"device_id\":\"dev-1\",\"lat\":-36.8485}\n";
    let packed = compress(data);
    let out = decompress(&packed, 1 << 20).expect("valid buffer");
    assert_eq!(out, data);
}
```

### Buffer of repeated telemetry lines

```rust
use pyxis_compress::compress;

fn main() {
    let line = b"{\"device_id\":\"dev-1\",\"device_type\":\"mobile_ios\",\"lat\":-36.8485000}\n";
    let buffer: Vec<u8> = line.iter().cycle().take(line.len() * 200).copied().collect();
    let packed = compress(&buffer);
    println!("{} -> {} bytes", buffer.len(), packed.len());
}
```

The test suite checks that this input shrinks by more than 5:1.

### Rejecting a bad or oversized buffer

```rust
use pyxis_compress::{decompress, Error};

fn main() {
    match decompress(b"not a buffer", 1 << 20) {
        Err(Error::BadMagic) | Err(Error::Truncated) => println!("discard"),
        Err(e) => println!("corrupt: {e}"),
        Ok(bytes) => println!("{} bytes", bytes.len()),
    }
}
```

## Format

A compressed buffer is a fixed 11-byte header followed by a body.

```text
magic "PZ1" | original length u32 LE | CRC-32 of original u32 LE | body
```

The body is a sequence of ops:

| Op byte | Meaning |
|---|---|
| `0x00` to `0x7F` | Literal run of `op + 1` bytes (1 to 128), followed by those bytes. |
| `0x80` to `0xFF` | Match of `(op & 0x7F) + 4` bytes (4 to 131), followed by a 2-byte LE distance (1 to 65 535) back into the output. |

The encoder finds matches with a hash of four bytes into a table of 2^15 entries. It indexes the
positions inside each match, so later data can refer back to them.

**Growth on incompressible input.** Literals cost one byte per 128 bytes, so random data grows by
about 1 percent plus the 11-byte header. The test suite asserts a bound of 1 percent plus 16 bytes.

**Maximum ratio.** A 131-byte match costs 3 bytes, so the format's ceiling is about 43:1. The
test suite checks that 100 000 identical bytes compress to under 2 400 bytes.

## Safety of decoding

`decompress` treats its input as hostile:

- the declared length is checked against `max_output` before anything is allocated;
- every literal and match is checked against the declared length, so output never exceeds it;
- every match distance must be between 1 and the number of bytes already produced;
- the decoded length must equal the header's length;
- the CRC-32 of the output must equal the header's CRC.

Every failure returns an `Error`. Nothing panics on bad input, and nothing is read past the end of
the buffer.

## Performance

The encoder is a single pass with one hash table allocation of 2^15 `usize` values per call. There
are no benchmarks in the repository yet, so no throughput figures are recorded here. Measure on the
target device before relying on a particular rate.

## Testing

```sh
cargo test -p pyxis-compress
```

The tests cover:

- round trips for empty, one-byte, four-byte and repetitive inputs;
- the ratio on repeated JSON telemetry lines and on a long run of one byte;
- bounded growth on random data;
- rejection of a wrong magic, a bad CRC, a truncated body, a too-small output limit and a match
  that points before the start of the output;
- randomised robustness tests in `tests/fuzz.rs`.

## Limitations

- Only the LZ77 format above is implemented. There is no entropy coding, so the ratio on text is
  lower than DEFLATE or Zstandard would give.
- The window is 64 KiB. The length field is `u32`, so inputs must be under 4 GiB. `compress` does
  not check this, and a larger input would write a wrong length. Callers must split large buffers.
- The format has no version beyond `PZ1`. A change to the format needs a new magic.
- Not yet used by any device. The mobile offline buffer is still a todo item.

## Licence

Dual-licensed under [MIT](../../LICENSE-MIT) OR [Apache-2.0](../../LICENSE-APACHE), as the
workspace is. Copyright (c) 2026 TPT Solutions.

See [CHANGELOG.md](CHANGELOG.md) for changes to this crate.
