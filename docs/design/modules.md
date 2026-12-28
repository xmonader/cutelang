# User modules for Cute

Written against commit 33fc96e and implemented later; "Where the
implementation differs" at the end lists what turned out otherwise. The C++ and
CMake shown here were hand-written and built in `exp-modules/` and
`exp-registry/` next to this file.

## The problem

All files of one `cute_target_sources` call form one unnamed module. A library
cannot be written in Cute and used from another target, two parts of a program
cannot both have a type called `Item`, nothing can be hidden from the rest of
the program, and only Qt modules can be imported.

## The design in one paragraph

A named module is one CMake target. Its name is given in CMake, not in the
source. `import Models` makes its public declarations visible. The importer
reads the imported module's `.cute` sources; there is no interface file. Each
named module is a C++ namespace. Programs without a module name compile exactly
as they do today.

The rule that keeps this sound: **importing a module never changes the C++ that
module generates.** Every property of a declaration is computed from its own
module and the modules that module imports.

## Syntax

```cmake
add_library(models STATIC)
cute_target_sources(models MODULE Models item.cute counter.cute)
target_link_libraries(models PUBLIC Qt6::Core)

add_library(store STATIC)
cute_target_sources(store MODULE Store USES models store.cute)

qt_add_executable(app)
cute_target_sources(app USES models store main.cute)   # no MODULE: as today
target_link_libraries(app PRIVATE Qt6::Widgets)
```

`USES` names module targets declared earlier. It adds the `target_link_libraries`
call itself (`PUBLIC` for libraries, `PRIVATE` for executables, plus
`<target>plugin` when that target exists).

```cute
// models/item.cute  (module Models)
object Item: QObject {
    prop name: String = ""
    @virtual fn describe() -> String { "item {name}" }
}
private fn normalize(s: String) -> String { s.trimmed() }   // module only

class Box<T> {
    var items: [T] = []
    fn put(v: T) { items.append(v) }
}
```

```cute
// app/main.cute
import Models
import Store

struct Item { key: String }            // our own Item: wins over imported ones

fn main() {
    let shelf = Models.Item()          // qualified name, always allowed
    let box = Box<Store.Item>()        // generic class from another module
    box.put(Store.Item(key: "pear", price: 4))
    print(shelf.describe())
}
```

### Names

- A module name matches `[A-Z][A-Za-z0-9]*`, is not `Qt` or `Cute`, does not
  start with `Q` and another capital, and is unique in the build.
- `import M` applies to the whole importing module, like `import Qt.Widgets`
  today. It makes M's public types, enums and functions visible without a prefix.
- `M.name` works in types, expressions and patterns (`Models.Color.Red`). A
  local, field or declaration called `M` shadows the module name.
- Lookup order: locals and members, the module's own declarations, imported
  modules, Qt.
- A declaration of your own wins over an imported one, silently. So adding a
  public name to a library cannot break a program that already uses that name.
- The same name in two imported modules is an error only where it is used.
- Importing M also loads the Qt modules M imports, and makes them visible.
- Imports are not re-exported. If `Store` exposes `Models.Item` in a signature,
  an importer of `Store` can call it, but must `import Models` to write `Item`.

### Public and private

Top-level declarations are public unless marked `private`, matching members.
`private fn`, `private struct`, `private enum`, `private class` and
`private object` are visible only inside their module. `private` on a member
keeps its meaning (the declaring type only). Today `private fn` at top level is
a syntax error, so this breaks nothing.

A public declaration cannot mention a private type in a public position: a
parameter, result, public field or property, signal argument, enum payload, base
type or generic argument. A private field may have a private type.

A default argument is evaluated at the call site, so a default in a public
signature is resolved in the declaring module and may only use public names.

## How the importer learns the API

It parses and checks the imported sources, then emits C++ only for its own
files.

`cute_target_sources` writes a manifest per target at configure time:

```
# build/models/cute_gen/models/Models.cutemod
module Models
source /abs/models/item.cute
source /abs/models/counter.cute
uses /abs/build/other/cute_gen/other/Other.cutemod
```

`cutec compile --manifest <file> --out-dir <dir>` reads it. The custom command
`DEPENDS` on the module's sources, every used module's sources, the manifests,
the bindings and the compiler.

Why sources and not an interface file:

- The importer needs far more than signatures: all fields including private ones
  (hashability, `==`, "must be set by `init`", ownership of generic arguments),
  generic bodies, default expressions, which functions may replace which owned
  fields, which results borrow from owned fields, struct method `const`-ness,
  `raw_return`, and source spans for go-to-definition. A `.qapi`-like file would
  have to grow attributes for each and a printer that round-trips them.
- Every new analysis would also need a new interface attribute. Forgetting one
  is a silent soundness hole.
- The cost is re-running `cutec`, not recompiling C++. `cutec check` of
  `tests/run/widgets/main.cute` takes 0.12 s here, mostly reading Qt bindings.

### Body changes do not recompile importers

`cutec` already rewrites a file only when its text changed
(`write_if_changed`), and CMake marks custom commands `restat` under Ninja. So
editing a body in `Models` re-runs `cutec` for importers, and nothing of theirs
is recompiled unless a generated file they include changed. Measured with the
hand-written graph:

```
== body-only edit in Models (non-generic)
[1/23] cutec: models
[5/20] Building CXX object models/CMakeFiles/models.dir/cute_gen/models/Models.item.cute.cpp.o
[6/20] Linking CXX static library models/libmodels.a
[7/20] cutec: store
[8/16] cutec: app
[9/9] Linking CXX executable app/app
== body edit of generic Box<T>::put
[6/16] Building CXX object store/CMakeFiles/store.dir/cute_gen/store/Store.store.cute.cpp.o
[9/10] Building CXX object app/CMakeFiles/app.dir/cute_gen/app/main.cute.cpp.o
```

(The second listing shows only the compile steps.) A generic body is a C++
template, so its users must recompile. That is why template bodies move to their
own header, included only by files that instantiate a generic class. Today they
sit at the end of the `.h`, where their `#line` numbers also change when
unrelated lines above them move.

A declaration change (public or private) recompiles importers.

With Unix Makefiles a clean build and a no-op rebuild work. I did not measure a
body edit under Makefiles.

## Generated C++

Named module files, flat in `cute_gen/<target>/`:

| File | Contents |
|------|----------|
| `Models.item.cute.h` | declarations in `namespace Models` |
| `Models.item.cute.tpl.h` | template bodies (only files with generic classes) |
| `Models.item.cute.cpp` | definitions |
| `Models.export.h` | `CUTE_API_Models` |

The names are flat and carry the module for a measured reason:
`qmltyperegistrar` writes `#include <item.cute.h>` with the bare file name. With
headers in a `Models/` subdirectory the registration file failed with
`error: 'Models' was not declared in this scope`, and two modules with an
`item.cute` would have been ambiguous.

```cpp
#ifndef CUTE_GEN_MODELS_ITEM_H        // module in the guard: with the stem only,
#define CUTE_GEN_MODELS_ITEM_H        // a second item.cute.h is skipped entirely
#include "Models.export.h"
namespace Models {
template <class T> class Box;
class CUTE_API_Models Item : public QObject {
    Q_OBJECT
    Q_PROPERTY(QString name READ name WRITE setName NOTIFY nameChanged)
public:
    virtual QString describe();       // @virtual
    ...
};
}
namespace Models::cute_fn { CUTE_API_Models QString greet(QString who); }
#endif
```

```cpp
#pragma once                          // Models.item.cute.tpl.h
#include "Models.item.cute.h"
namespace Models {
template <class T> void Box<T>::put(T v) { items.append(std::move(v)); }
}
```

```cpp
#pragma once                          // Models.export.h
#include <QtCore/qglobal.h>
#if defined(CUTE_STATIC_Models)
#  define CUTE_API_Models
#elif defined(CUTE_BUILD_Models)
#  define CUTE_API_Models Q_DECL_EXPORT
#else
#  define CUTE_API_Models Q_DECL_IMPORT
#endif
```

- Importers write `::Models::Item`. Inside `Q_PROPERTY` and signal
  declarations they write `Models::Item*` so that moc records the same spelling
  as the declaring module.
- A property of an imported object type needs
  `Q_MOC_INCLUDE("Models.item.cute.h")`.
- QML element names stay unqualified (`Counter`); the URI separates modules.
- A module without a name keeps today's file names, guards, global namespace and
  template placement, byte for byte.

## Ownership across modules

`owned`, `child`, `weak`, `@parent`, `@transfer` and `@owned` are part of the
declaration, so they need nothing new.

The effect summaries (`Symbols::replaces` and `returns`) are computed per module
in dependency order and keyed by `(module, function name)`. An importer's own
analysis starts from the summaries of what it imports, including effects on
private fields, because a public function may hand out a reference into one.

This means a body change in a library can make an importer stop checking. The
message has to say why:

```
error: `first` may be used after it was replaced: `Models.reset` replaces `items`
```

Liveness at run time: `cute::Registry` in `runtime.h` is a function-local
static. Built as a shared library with hidden visibility, the library and the
program each get their own registry, so an object tracked in one is unknown to
the other. Measured with the real header:

```
flags: default: one registry
flags: -fvisibility=hidden -fvisibility-inlines-hidden: TWO registries
```

The runtime's shared state (the registry, `argc`, `argv`) must be marked
default visibility. On Windows each DLL gets its own copy whatever the
attribute, so shared Cute modules are refused there in version 1.

## Rules that exist only across modules

1. **Overriding needs `@virtual`.** Today `find_virtuals` makes a method virtual
   when something in the program overrides it. That would change a library's C++
   depending on who imports it. A method can be overridden from another module
   only if it is declared `@virtual`.
2. **An override cannot change the base's C++ result type.** `raw_return`
   (commit 33fc96e) spreads both ways between a method and its overrides. Across
   modules it only spreads downward. So an override of a non-`@invokable` method
   cannot be `@invokable`, a slot or `async`.
3. **An override in another module cannot replace an `owned` field declared in
   the base's module.** The base was checked without knowing about it.
4. **QML.** A type reachable from a QML interface must come from a module that
   itself uses QML (`import Qt.Qml`, `import Qt.Quick` or `@qml`), because only
   then are its accessors and `cute::keep` calls generated.
5. `--checked` comes from the one global CMake option, so all modules agree.

Whole-program properties found in the compiler and how each is handled:

| Property | Today | Across modules |
|----------|-------|----------------|
| `virtuals` | any override in the program | own module, plus `@virtual` |
| `uses_qml` | any file | per module |
| `adapt_owned_returns` | depends on `uses_qml` | per module |
| `adapt_raw_returns` | both directions | downward only across modules |
| `replaces`, `returns` | by name | by module and name |
| `qobject_bases` | all loaded types | per module |
| struct `const` methods | from bodies | per module |

## Cycles

The `uses` graph must have no cycles. `USES` requires the target to exist, so
CMake order already prevents most of them. `cutec` still checks the manifests,
because static libraries are allowed to link in a cycle:

```
error: modules import each other: `Models` -> `Store` -> `Models`; move what both need into a third module
```

The usual way to hit this is writing `import Store` inside `Models`, which gets:

```
error: unknown module `Store`; if it is one of yours, add its target to `USES`. Modules cannot import each other in a cycle
```

## Static and shared libraries

Both work. Measured: static, and shared with
`CXX_VISIBILITY_PRESET hidden`, run with identical output and no warnings. With
the export macro emptied the shared build fails to link
(``undefined reference to `Models::Item::qt_metacast(char const*)'``), so every
generated class and free function carries it, private ones too (generic bodies
and test targets call them).

A library with `@qml` objects calls `qt_add_qml_module` itself, as an app does:

```cmake
qt_add_qml_module(models URI Models VERSION 1.0
  OUTPUT_DIRECTORY "${CMAKE_BINARY_DIR}/qml/Models")
```

(`NO_RESOURCE_TARGET_PATH` is rejected for libraries, and without the matching
output directory CMake warns.) For a static library the program must link
`modelsplugin`; without it QML says `module "Models" plugin "modelsplugin" not
found`. Linking it was enough, no `Q_IMPORT_QML_PLUGIN` was needed. `USES`
links it.

## Language server and `cutec check`

- CMake writes `${CMAKE_BINARY_DIR}/cute_modules.txt`, one manifest path per
  line.
- `cutec check --manifest <file>` checks that module and everything it uses.
- The server looks for `cute_modules.txt` in the file's ancestors and their
  `build*/` directories, and picks the manifest that lists the file. Without one
  it falls back to today's scan of the neighbouring `CMakeLists.txt`.
- Errors in an imported file are published on that file. Go-to-definition
  works across modules because the sources are in the file table.
- Editing a library does not refresh diagnostics of other open importers until
  they change. Acceptable for version 1.

## Error messages

| Situation | Message |
|-----------|---------|
| unknown import | ``unknown module `X`; if it is one of yours, add its target to `USES`. ...`` |
| ambiguous use | ``` `Item` is declared in `Models` and `Store`; write `Models.Item` ``` |
| private name | ``` `normalize` is private to module `Models` ``` |
| not imported | ``` `Item` belongs to module `Models`; add `import Models` ``` |
| private type in public signature | ``public function `load` uses `Cache`, which is private to this module`` |
| override without `@virtual` | ``` `describe` of module `Models` is not `@virtual`, so it cannot be overridden here ``` |
| override changes result type | ``` `describe` cannot be `@invokable`: `Item.describe` in module `Models` is not ``` |
| override replaces base field | ``an override cannot replace `current`, an `owned` field of module `Models` `` |
| QML through non-QML module | ``` `Item` is used by QML, so module `Models` needs `import Qt.Qml` ``` |
| cycle | see above |
| CMake, `USES` of a non-module | ``cute_target_sources(app USES foo): `foo` has no MODULE`` |
| CMake, shared on Windows | ``shared Cute modules are not supported on Windows`` |

## Rejected alternatives

| Alternative | Reason |
|-------------|--------|
| Generated interface file (`.qapi` style) | Must carry every analysis result; see above. Revisit only for shipping binaries without sources. |
| `module Models` line in each source file | Repeats what CMake already says and the two can disagree. |
| One module per file or directory | Adds `import` between files of one program, breaking existing programs. |
| C++20 modules | moc and AUTOMOC work on headers. |
| Name mangling (`Models_Item`) instead of namespaces | Unreadable in gdb, qDebug and hand-written C++. |
| All public methods `virtual` | Every call on a library object becomes virtual and the ownership checker must assume overrides it cannot see. |
| `pub` keyword | Members are already public by default; two rules would confuse. |
| Ambiguity error at the `import` line | A library adding a name would break programs that never use it. |

## Compiler changes by file

| File | Change |
|------|--------|
| `main.rs` | `--manifest`; load used modules; emit outputs only for own files; cycle check |
| `symbols.rs` | a module id per file and declaration; lookup by `(module, name)` with visibility; `private` checks; per-module runs of `find_qml`, `adapt_*`, `find_replaced`; default arguments resolved in the declaring module |
| `parser.rs` | `private` on top-level declarations; dotted module qualifiers in expressions and patterns |
| `lower.rs` | resolve `M.name`; emit qualified names; cross-module override and field rules |
| `emit.rs` | namespaces, file names, guards, export macro, `.tpl.h`, `Q_MOC_INCLUDE`, `virtual` from `@virtual`; replace the `d.file < programs.len()` test for "our file" with the module id |
| `qml.rs` | rule 4 |
| `lsp.rs` | manifests instead of splitting CMake text |
| `types.rs` | type names carry the module (`Ty::Object` and friends hold a module-qualified name) |
| `cmake/CuteConfig.cmake` | `MODULE`, `USES`, manifests, export defines, plugin link |
| `runtime/cute/runtime.h` | default visibility for shared state |

## Dependencies on the other designs

- **Function types:** a public signature with a function type, and the effects
  of calling a function value that came from another module, must be defined
  there. A conservative "may replace any field it can reach" is enough.
- **Generic functions:** their bodies go in `.tpl.h` like generic classes.
- **Interfaces:** an interface implemented across modules needs an IID that
  includes the module name, and interface methods are virtual by definition
  (no `@virtual`).
- **Lists of objects in fields:** containers that own objects add effects
  (removal replaces) that the per-module summaries must include.

## Risks

1. `types.rs` and `symbols.rs` key everything by bare name. Making names
   module-aware touches most of `lower.rs`. This is the bulk of the work.
2. A new whole-program analysis added later can break the invariant silently.
   Step 1 adds a test that catches it.
3. Commit 33fc96e and the ownership work are moving. The table of whole-program
   properties must be rechecked before step 6.
4. Effects merged by field name can reject correct importer code. Keying by
   `(module, type, field)` fixes it if it happens.
5. Two modules with a QML element of the same name in one `.qml` file need
   `import Store as S`; that is normal QML.
6. Not tried: moc with a leading `::` in type names, Qt Creator, `qmllint`,
   cross compiling, installing a module for another build tree.

## Implementation steps

Each step is one or a few commits. "Unchanged" means goldens in `tests/emit`,
`tests/run` and `examples` pass without edits.

| # | Step | Depends on | Acceptance test |
|---|------|------------|-----------------|
| 1 | Module id on files and declarations; analyses run per module; a golden test that compiles a module alone and as an import and compares its C++ | none | Unchanged. |
| 2 | `--manifest` for a leaf module: namespace, flat names, guard, export macro, `.tpl.h` | 1 | Golden: `Models` with `Item`, `Box<T>`, `greet` produces the files above. |
| 3 | `uses`, `import M`, unqualified and `M.name` lookup | 2 | `Models{struct Item{n: Int}}`, app `struct Item{s: String}`, prints `{Models.Item(n: 1).n} {Item(s: "a").s}` as `1 a`. A second import with `Item` and a bare use gives the ambiguity error. |
| 4 | CMake `MODULE` and `USES`, `cute_modules.txt` | 3 | `tests/run/multi` (three targets) builds with Ninja and prints `1 a`; a test script edits a body and asserts no importer object file is rebuilt. |
| 5 | Top-level `private`, public-signature rule, default arguments | 3 | `Models.normalize("x")` fails with the private message; `fn f() -> Cache` with `private struct Cache` fails; a default using a public `const`-like function works from the app. |
| 6 | Effects across modules | 4 | Library `class Shelf { owned var item: QListWidgetItem? ... fn reset() }`; app borrows, calls `reset`, uses: the compile error naming `reset`. The fixed version runs. |
| 7 | `@virtual`, override rules 1 to 3 | 4 | App overrides `Models.Item.describe`, a `Models` function calling it prints the app's text; removing `@virtual` gives the error. |
| 8 | Generic classes across modules | 4 | `Box<Store.Item>` built in `Store`, extended in the app, prints `pear of 2`. |
| 9 | QML across modules, rule 4 | 4 | Library with `@qml object Counter`, app QML does `import Models; Counter{}`, calls `bump()`, prints `1`. Without `import Qt.Qml` in a library type used by QML: the error. |
| 10 | Shared libraries, runtime visibility | 6 | `tests/run/multi` with `SHARED` and hidden visibility: a tracked object deleted in the library stops the app with the "already deleted" message. |
| 11 | Cycle and unknown-module messages | 3 | Two hand-written manifests that use each other give the cycle message. |
| 12 | `cutec check --manifest`, language server | 4 | `test_lsp.py`: definition from `main.cute` lands in `item.cute`; an error typed into `item.cute` is published on it. |

## Where the implementation differs

Function values, generic functions, interfaces, owned lists and the callback
analysis were merged after this design was written.

- **No module ids.** Declarations of a named module carry their module in their
  name (`Models.Item`), written by a pass over the syntax tree (`resolve.rs`).
- **Rule 3 is replaced.** An override replacing an owned field of its base is
  not rejected. Effects are keyed by bare names and also flow through closures
  and interfaces, so a rule about overrides alone would not be sound. Instead a
  named module assumes that any function value, interface method or `@virtual`
  method may call code that replaces whatever its public functions and fields
  can. An importer recomputes effects over its own and all used syntax trees.
- **Rule 2** is checked as: an override cannot return a borrowed reference
  where the method of the other module returns a checked one.
- **A declaration cannot have the name of a module** (it was to shadow it): the
  module is a C++ namespace, and a type of the same name inside it would break
  the names moc records.
- **Manifests** are `<target>.manifest` files with `module`, `source`, `uses`,
  `helper` and `test` lines. A test of a library has its own manifest.
- **`.cute.tpl.h`** is written for every file of a named module, empty when
  there are no templates, so that CMake can declare the outputs.
- **QML.** Every public object and struct of a module that imports QML is
  prepared for QML, as far as QML can use it.
- **`USES`** sets the link properties directly, so that it does not conflict
  with the keyword or plain form of the caller's `target_link_libraries`.
- **Private names** never appear in the messages of an importer; a requirement
  that comes from a private class is reported for the public one that uses it.

Whole-program properties, as implemented:

| Property | How an importer learns it |
|----------|---------------------------|
| Types, fields, methods, signatures, defaults | from the used module's checked symbol table |
| `virtual` methods | own overrides plus `@virtual`; a method of a used module is overridable only if marked, a Qt virtual or an interface method |
| `replaces`, `returns`, `value_effects`, takers | recomputed over all syntax trees; conservative node for unknown importers in a named module |
| Callbacks that are only called (`callbacks.rs`) | recomputed over all syntax trees; `@virtual` methods count as overridden in a named module |
| Owning, hashable, comparable, carries a function | from the complete type information, private fields too |
| Generic requirements and uses, keys | exported and concatenated |
| Adapted owned returns and parameters, `const` methods, `raw_return` | decided by the declaring module; an override follows |
| Interface conformance | checked by the implementing module |
| QML interface | decided by the declaring module and merged |
| Application class | union of all modules |
| `uses_qml` | per module; importing a module that uses QML counts |
| Qt types that must be QObjects, made by Qt | per compile, with no effect on a used module's C++ |
| Qt imports | union of the used modules' |
| Constants | name and type from the used module's symbol table; the cycle check is the declaring module's, since a module cannot reach back into its importers without an object |
