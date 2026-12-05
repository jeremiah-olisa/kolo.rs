# Checked-in malformed corpus

These files are compiled into `ffi-fuzz` with `include_bytes!` / `include_str!`,
so the harness always runs the checked-in inputs even when invoked from another
working directory. They contain no keys, DSNs, tokens or personal data.

| File | Used as |
|---|---|
| `operations.txt` | The 27 operation names. Invalid and unknown names are generated on top. |
| `malformed_json.txt` | Hostile JSON payloads, one per line, fed to every operation. |
| `truncated.txt` | Payloads cut mid-token. |
| `bad_utf8.bin` | Raw bytes that are not valid UTF-8 (no interior NUL). |
| `embedded_nul.bin` | Raw bytes containing interior NULs; `CStr` must stop at the first NUL. |

The harness also generates, from a deterministic xorshift64\* stream, at least
10,000 inputs covering truncation, byte mutation, invalid UTF-8, embedded NULs,
deep nesting, huge numbers, wrong types, unknown operations and huge lengths.
