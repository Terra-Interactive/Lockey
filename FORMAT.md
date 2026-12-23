# The `.lockey` file format (version 1)

This format is published so that a `.lockey` file can always be opened, with
the password, by any implementation that follows this document, not only by
the Lockey app.

All integers are little-endian.

```
offset  size  field
0       6     magic: ASCII "LOCKEY"
6       2     format version (u16) = 1
8       4     params_len (u32, max 1 MiB)
12      n     params: UTF-8 JSON object
.       4     slots_len (u32, max 1 MiB)
.       m     slots: UTF-8 JSON array
.       ...   encrypted stream, to end of file
```

## params (immutable)

```json
{
  "cipher": "xchacha20poly1305-stream-be32",
  "chunk_size": 65536,
  "stream_nonce": "<base64, 19 bytes>",
  "compression": "zstd",
  "payload": "tar"
}
```

The **AAD** (additional authenticated data) is every byte of the file from
offset 0 up to and including the params JSON: `magic || version || params_len || params`.
It is bound into every key slot and every stream chunk, so changing any of it
makes the file fail to open.

## slots (rewritable)

Each slot holds the same random 32-byte **master key**, wrapped with a key
derived from one way of unlocking it. A reader tries the slots in turn.
Slots can be added or replaced without re-encrypting the payload.

### `password`

```json
{
  "kind": "password",
  "kdf": { "alg": "argon2id", "m_cost_kib": 65536, "t_cost": 3, "p_cost": 4, "salt": "<base64, 16 bytes>" },
  "nonce": "<base64, 24 bytes>",
  "wrapped_key": "<base64, 48 bytes>"
}
```

- KEK = Argon2id v1.3 (`password` as UTF-8 bytes, `salt`, costs as given), 32-byte output.
- master key = XChaCha20-Poly1305 decrypt(key = KEK, nonce, ciphertext = `wrapped_key`, aad = AAD).

Readers should refuse absurd costs (Lockey caps m at 4 GiB, t and p at 64).
Unknown slot kinds must be skipped, not treated as an error.

## Encrypted stream

The STREAM construction (Hoang, Reyhanitabar, Rogaway, Vizár 2015) with a
32-bit big-endian counter, as implemented by RustCrypto `aead::stream::*BE32`,
over XChaCha20-Poly1305 keyed by the master key:

- per-chunk nonce = `stream_nonce (19) || counter u32 BE (4) || last_flag (1)`,
  `last_flag` = 1 for the final chunk, else 0; counter starts at 0.
- every chunk uses AAD as associated data.
- every non-final chunk carries exactly `chunk_size` plaintext bytes
  (`chunk_size + 16` ciphertext bytes). The final chunk carries fewer,
  possibly zero.

A reader must treat a final chunk that doesn't verify, or any bytes after
it, as corruption. That makes truncation, reordering and appended data
detectable.

## Payload

The decrypted stream is a zstd stream holding a tar archive (GNU long names
allowed). The archive contains exactly one top-level directory, the locked
folder, whose name is therefore only visible after decryption.
