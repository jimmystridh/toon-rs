# Changelog

## Unreleased

## v3.1.0 (2026-12-23)
- feat!: remove the `de_direct` feature. It could not read v3.0 arrays into typed values: decoding failed or lists came back empty. Drop it from your `features` list; decoding needs no other change
- fix(decode): an empty object no longer swallows the fields after it (`{"a":{},"b":1}`)
- fix(decode): quoted keys with a dot no longer get an invisible U+200B in front
- fix(decode): numbers beyond 64-bit integers keep their value, and those beyond `f64` stay strings
- fix(decode): read empty arrays in list items, cells with another delimiter or a colon, blank lines after a header, spaces after a value and CRLF line endings
- fix(decode): strict mode refuses content after the end of the value, and wrong counts in nested arrays
- fix(decode): `Option`, newtype and enum values can be deserialized
- fix(encode): numbers are canonical inside arrays and objects too (`84`, not `84.0` or `1e20`)
- fix(encode): `[{}]` is written as a list, and strings starting like a pre-v3.0 table header are quoted
- fix(encode): structs are no longer lost with key folding, and enum variants encode like their JSON value
- fix: `indent` applies to list items, in both directions

## v0.2.0 (unreleased)
- feat(core): align encoder with TOON v1.4 canonical number formatting
- feat(decode): treat tokens with forbidden leading zeros as strings
- feat(encode): normalize non-finite floats (NaN/±Infinity) to `null`
- chore(spec): update conformance fixtures to v1.4.0
- docs: document type normalization policy and update spec references to v1.4

- Decode performance: zero-copy scanner, borrowed splitter, numeric fast paths
- Decode performance: zero-copy scanner, borrowed splitter, numeric fast paths
- Direct serde::Deserializer over the scanner (feature `de_direct`)
- Optional perf: `perf_memchr`, `perf_smallvec`, `perf_lexical`
- Benchmarks with Criterion and baseline compare instructions
- CLI `toon-cli` with JSON ↔ TOON
- Strict validation (indentation, tabular checks)
- Spec conformance tests (enable with `TOON_CONFORMANCE=1`)
- Optional `chrono` feature for DateTime
