---
title: Types, errors and modules
summary: Structs, enums, generics, interfaces and Result, with CMake targets as modules.
---

Besides objects there are value `struct`s, reference-counted `class`es, `enum`s
that carry data, generic functions and classes, and `interface`s. A failure is a
`Result` value and `?` passes it on; there are no exceptions.

```cute
interface Shape {
    fn area() -> Float
    fn describe() -> String { "a shape of {area()}" }
}

class Square: Shape {
    let side: Float

    init(side: Float) { self.side = side }

    fn area() -> Float { side * side }
}

class Circle: Shape {
    let radius: Float

    init(radius: Float) { self.radius = radius }

    fn area() -> Float { 3.14 * radius * radius }
}

fn largest<T: Comparable>(values: [T]) -> T? {
    var best: T? = null
    for v in values {
        if best == null || v > best! {
            best = v
        }
    }
    best
}

fn main() {
    let shapes: [Shape] = [Square(side: 2.0), Circle(radius: 1.0)]
    for s in shapes {
        print(s.describe())
    }
    print("{largest([3, 9, 4]) ?? 0}")
}
```

```output
a shape of 4
a shape of 3.14
9
```

## Modules

All files passed to one `cute_target_sources` call form one module and see each
other without `import`. A CMake library can be given a module name, and targets
that list it in `USES` import it. `private` keeps a declaration inside its
module. `examples/15-modules` is a complete project.
