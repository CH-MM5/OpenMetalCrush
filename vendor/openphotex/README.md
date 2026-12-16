# OpenPhotex (vendored)

The Rust port of [OpenPhotex](https://github.com/juanputrerasm/OpenPhotex) 1.7.6, its `rust/crates/openphotex` and
`rust/crates/openphotex-sim` sources as of OpenPhotex commit 41d0df8. Apache-2.0 (LICENSE).

One local change is not in OpenPhotex yet: `openphotex-sim/src/mtm2/truck/controls.rs` and `drivetrain.rs` carry the
manual gear shifting and keyboard throttle release of commit 2377133 (manual shifts at any speed, Park only when
stopped, the throttle ramped down on release with manual shifting). Copying the sources again drops it until it is
made in OpenPhotex.

Do not edit these files here. Change OpenPhotex, then copy its sources again with `tools/vendor-openphotex.sh`.
The conformance tests and their fixtures stay in the OpenPhotex repository.

`openphotex-sim/src/mtm2/truck/recovery.rs` and `state.rs` also carry the OpenPhotex change for Community Patch 4
beta 0.55 (`cpu_self_right`, `face_target`, `stuck_anchor`) from OpenPhotex 41d0df8; they were copied by hand. Note
that `controls.rs` and `drivetrain.rs` here differ from OpenPhotex (OMC's manual-shifting change), so running
`tools/vendor-openphotex.sh` as it stands would undo that change.
