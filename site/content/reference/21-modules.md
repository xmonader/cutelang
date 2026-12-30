---
title: Modules, imports and visibility
summary: How files form modules, libraries with a module name, import, private and cross-module rules.
---

## One module

All files of one `cute_target_sources` call, or of one `cutec` command, form one
module. They see each other's declarations in any order, without `import`. Two
files may name each other's types, but cannot each store a value (`struct` or
`enum`) of the other in a field, payload, default or signature of a signal,
slot or invokable.

## Qt modules

`import Qt.Widgets` makes a Qt module visible. `Qt.Core` always is. The modules
are `Qt.Core`, `Qt.Gui`, `Qt.Widgets`, `Qt.Network`, `Qt.Qml`, `Qt.Quick`,
`Qt.Sql`, `Qt.Svg`, `Qt.SvgWidgets`, `Qt.PrintSupport`, `Qt.Xml`,
`Qt.QuickControls2`, `Qt.QuickWidgets`, `Qt.UiTools`, `Qt.DBus`, `Qt.OpenGL`,
`Qt.OpenGLWidgets` and `Qt.Help`. Each brings the ones it builds on. CMake links
the libraries: a program with `import Qt.Sql` names `Qt6::Sql` in
`target_link_libraries`.

```cute error
import Qt.Foo
```

```text
main.cute:1:8: error: unknown Qt module `Qt.Foo`: the modules are `Qt.Core`, `Qt.Gui`, `Qt.Widgets`, `Qt.Network`, `Qt.Qml`, `Qt.Quick`, `Qt.Sql`, `Qt.Svg`, `Qt.SvgWidgets`, `Qt.PrintSupport`, `Qt.Xml`, `Qt.QuickControls2`, `Qt.QuickWidgets`, `Qt.UiTools`, `Qt.DBus`, `Qt.OpenGL`, `Qt.OpenGLWidgets`, `Qt.Help`
  1 | import Qt.Foo
    |        ^^^^^^
```

## Libraries with a module name

A library gets a module name in CMake; other targets list it in `USES`.

```cmake
add_library(catalog STATIC)                 # or SHARED
cute_target_sources(catalog MODULE Catalog catalog.cute)
target_link_libraries(catalog PUBLIC Qt6::Core)

qt_add_executable(app)
cute_target_sources(app USES catalog main.cute)
```

`USES` names library targets defined earlier and links them. It does not link Qt
or QCoro: a library whose public interface needs one links it `PUBLIC`.

A module name begins with a capital, holds only letters and digits, is not `Qt`,
`Cute`, `Test`, a word C++ reserves or a name like Qt's classes, and is unique
in the build. It is the C++ namespace of the module, so no declaration may have
the name of a module.

## `import`

With this library:

```cute part
// catalog.cute, module Catalog
struct Product {
    name: String
    cents: Int
}

private fn secret() -> Int { 1 }

object Shelf: QObject {
    fn label() -> String { "shelf" }
    @virtual fn title() -> String { "plain" }
}
```

a user writes:

```cute part
// main.cute, in a target with USES catalog
import Catalog

object Fancy: Catalog.Shelf {
    override fn title() -> String { "fancy" }
}

fn main() {
    let p = Product(name: "saw", cents: 900)
    let q = Catalog.Product("kite", 1)
    print("{p.name} {q.cents} {Fancy().title()}")
}
```

`import M` makes the public types, enums and functions of `M` visible in the
whole importing module. `M.name` works in types, expressions and patterns. A
name means, in this order: a local or member, a declaration of your module, one
of an imported module, a Qt type. A name that two imported modules declare is an
error where it is used. Imports are not passed on, and modules cannot import
each other in a cycle. A module that is not in `USES` cannot be imported.

```cute error
import Catalog

fn main() {}
```

```text
main.cute:1:8: error: unknown module `Catalog`; if it is one of yours, add its target to `USES`. Modules cannot import each other in a cycle
  1 | import Catalog
    |        ^^^^^^^
```

## Public and private

A top-level declaration is public unless it says `private`: `private fn`,
`private struct`, `private enum`, `private class`, `private object`,
`private let`. A private one is visible to its module and the module's tests. A
public declaration cannot show a private type.

A program that names `secret()` of the library above is refused with
``error: `secret` is private to module `Catalog` ``.

A public declaration that shows a private type is refused in a library with a
module name:

```cute part
// module Lib
private struct Hidden { x: Int }
fn leak() -> Hidden { Hidden(1) }
```

```text
lib.cute:3:4: error: public function `leak` uses `Hidden`, which is private to this module
```

## Differences across modules

- An `object` of another module overrides a method only when it is marked
  `@virtual`, overrides a Qt virtual, or belongs to an interface. For the
  library above, overriding `label` is refused with
  ``error: `label` of module `Catalog` is not `@virtual`, so it cannot be overridden here``.
- A library is checked without knowing its importers, so a borrow ends at calls
  of function values, interface methods and `@virtual` methods that might
  replace what its public functions and fields can.
- QML: a struct or object of another module can be given to QML only when that
  module imports `Qt.Qml` or `Qt.Quick` itself.
- A generic class is checked where an instance is made.

CMake writes a manifest for each target with a module or `USES` and lists them
in `cute_modules.txt` in the build directory. `cutec check --manifest FILE`
checks one and what it uses.
