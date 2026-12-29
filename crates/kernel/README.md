# Viafold routing kernel

This crate contains the street graph, transit timetable, routing
algorithms and saved network format used by
[Viafold](https://github.com/ToniFdezG/viafold). Use the matching
`viafold` crate for the typed engine, cancellation, input validation
and a shared routing thread budget.

The kernel has a separate, lower-level API. Its types can change
between preview builds. Check the [migration notes](https://github.com/ToniFdezG/viafold/blob/main/RELEASES.md)
before reusing a saved graph. The library builds on its own. The
unit tests use the synthetic inputs in the companion `viafold`
archive. See the [package check](https://github.com/ToniFdezG/viafold/blob/main/docs/installation.md#verify-the-rust-packages)
for the directory layout.

Original work is available under the MIT license. Keep the included
`LICENSE`, `THIRD_PARTY.md` and `licenses` directory when
redistributing the source.
