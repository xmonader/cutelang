## Current State
- Done: design draft in docs/DESIGN.md (2026-12-18). No code yet.
- Next: user confirms scope and the three open decisions in DESIGN.md, then M0 (Makefile, cargo workspace, CMake module, hello.cute).
- Blocked: nothing.

## Key Decisions
- Compile to C++ and run Qt 6's real moc via AUTOMOC; never emit moc output directly (format changes per Qt version). (2026-12-18)
- Compiler in Rust; bindings from Qt metatypes JSON + libclang + ownership overrides. (2026-12-18)
- Keep Qt's camelCase names verbatim in bindings. (2026-12-18)

## Environment Notes
- Qt 6.10.2. `moc` on PATH is Qt 5.15; Qt 6 moc is /usr/lib/qt6/libexec/moc. Always use find_package(Qt6).
- libclang 21 at /usr/lib/llvm-21/lib/libclang.so; no Python clang module.
