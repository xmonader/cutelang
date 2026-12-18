## Current State
- Done: design (docs/DESIGN.md), syntax rules (docs/SYNTAX.md), milestone plan (docs/PLAN.md), 11 target examples + 11 fail cases in examples/. No compiler code yet. (2026-12-18)
- Next: M0 in docs/PLAN.md (Makefile, cargo workspace, lexer, CMake module, examples/01-hello).
- Blocked: nothing.

## Key Decisions
- Listed in docs/PLAN.md "Decisions taken". Syntax is Qt-native, not Vala-like (user, 2026-12-18).

## Environment Notes
- Qt 6.10.2. `moc` on PATH is Qt 5.15; Qt 6 moc is /usr/lib/qt6/libexec/moc. Always use find_package(Qt6).
- libclang 21 at /usr/lib/llvm-21/lib/libclang.so; no Python clang module. QCoro install status unchecked.
