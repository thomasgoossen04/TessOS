# Wire format

This page covers the bytes `g1-ipc` puts on a socket or pipe: the frames that carry calls, and the
binary encoding of messages. Both sides of a connection must use the same `g1-ipc` wire format.

## Frames

A connection is a byte stream of frames. Each frame is a 16-byte header, then 8 bytes for each
attached descriptor, then the payload:

| Offset | Size | Field | Meaning |
|---|---|---|---|
| 0 | 4 | `len` | payload bytes, little-endian, at most `MAX_MESSAGE_BYTES` |
| 4 | 2 | `fds` | attached descriptors, little-endian, at most `MAX_FDS` |
| 6 | 1 | `kind` | `1` data, `2` cancel, `3` release descriptors |
| 7 | 1 | `flags` | `1` open, `2` end, `4` message, `8` opener |
| 8 | 8 | `call` | call id, little-endian |

A call is named by its id and by which side opened it: the `opener` flag is set on every frame
sent by the side that opened the call. Each side numbers its own calls from 1, and the two
numberings never collide, so neither side has a special role. That is what lets either end of a
`pair` open calls without agreeing on anything first.

- **Data** frames carry a call's traffic. `open` is set on the first frame of a call (the call
  appears at the peer's `next_call`), `message` when the payload is a message (`finish` sends a
  data frame without one), and `end` when the sender has finished its direction. A request with
  its whole body is a single frame with `open | message | end`, and so is a `reply`.
- **Cancel** frames end a call in both directions. Frames for a call the receiver no longer has
  (dropped or cancelled) are discarded.
- **Release descriptors** frames tell a macOS or Windows sender that the receiver has taken the
  descriptors of its oldest frame that carried any, so the sender can close its copies.

A header with an unknown kind or flag, a size over the limits, or a second `open` for a live call
is a protocol error: the receiving side closes the connection.

## Descriptors

On Linux and macOS, the descriptors of a frame are sent as one `SCM_RIGHTS` control message with
the frame's first byte, and the 8-byte slots in the frame are zero. The receiver queues every
descriptor it receives in order, and each frame takes as many from the front of the queue as its
header names. A descriptor arrives no later than the byte it was sent with, so this holds however
the kernel splits the stream into reads.

On macOS a socket can arrive broken when no process has it open while it is on its way. The sender
therefore keeps its descriptors open until the receiver sends a release frame.

On Windows the slots hold the sender's handle values. The receiver duplicates each one out of the
sender's process with `DuplicateHandle`, then sends a release frame. A value that isn't a handle
in the sender's process makes the duplication fail. The receiver never treats a value from the
wire as one of its own handles.

## Message encoding

A message's payload is its `Message` encoding, which has no tags, names or padding beyond what the
table below lists:

| Type | Encoding |
|---|---|
| `u8`..`u128`, `i8`..`i128`, `f32`, `f64` | fixed width, little-endian |
| `usize`, `isize` | as `u64`, `i64` |
| `bool` | one byte, `0` or `1` |
| `char` | its code point as `u32` |
| `()` | nothing |
| `String` | length as a varint, then UTF-8 bytes |
| `Vec<T>`, `BTreeMap<K, V>` | length as a varint, then each item (each key, then its value) |
| `[T; N]`, tuples | each item, no length |
| `Option<T>` | `0`, or `1` then the value |
| `Result<T, E>` | `0` then the value, or `1` then the error |
| `Box<T>` | the value |
| derived struct | each field in declaration order |
| derived enum | variant index (from 0, in declaration order) as a varint, then its fields |

Varints are unsigned LEB128: seven bits per byte, low bits first, the high bit set on every byte
but the last.

A length can't exceed the bytes left in the message, so a forged length fails at once instead of
making the decoder reserve memory for it. A consequence is that a `Vec` of a type that encodes to
zero bytes, such as `()`, decodes only while it has no more items than bytes follow it.
