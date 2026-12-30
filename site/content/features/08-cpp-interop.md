---
title: Qt and C++
summary: Cute uses Qt through generated bindings and produces C++20; calling your own C++ from Cute is not supported.
---

## Qt from Cute

Cute code uses Qt's own names (`addWidget`, `setText`, `QSaveFile`), so the Qt
documentation applies. A property is used as a property (`label.text = "x"`). The
declarations of Qt live in `.qapi` files in `bindings/qt6`, generated from Qt's
headers and metadata by `cute-bindgen`, with hand-written rules for ownership.
The committed files describe Qt 6.10.2. `make bindings` regenerates them for the
installed version.

Modules with bindings: Core, Gui, Widgets, Network, Qml, Quick, Sql, Svg,
SvgWidgets, PrintSupport, Xml, QuickControls2, QuickWidgets, UiTools, DBus,
OpenGL, OpenGLWidgets and Help. Multimedia, Charts, WebSockets, SerialPort and
PDF have none. A function whose parameters Cute cannot express, such as a raw
buffer or a function pointer, is left out, and `cute-bindgen --report` lists
what was left out.

## The output is C++

`cutec` writes headers and `.cpp` files that CMake compiles with the rest of the
target. An `object` becomes a `QObject` subclass with `Q_OBJECT`, a `struct` a
plain value type, `[T]` a `QList<T>`, and `String` a `QString`. The C++ has
`#line` directives, so a debugger shows the `.cute` lines.

The other direction has a limit: there is no supported way to declare your own
C++ functions for Cute code to call. A CMake target can still link a C++ library
that does its own registration. `apps/sqlview` does this to reach SQLite's
interrupt function, and its Cute code talks to it through SQL.
