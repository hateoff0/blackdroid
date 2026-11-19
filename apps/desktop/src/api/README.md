# Desktop API bindings

`generated/` is written by `cargo xtask types` from the Rust DTOs in `bdroid-proto`; do
not edit it by hand. CI runs `cargo xtask types --check` and fails when the checked-in
bindings drift from the wire types.

The launcher imports the RPC request/response types and the error envelope from
`generated/index.ts`. The Rust definitions remain the single source of truth.
