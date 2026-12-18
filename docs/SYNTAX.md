# Cute syntax reference

The examples in `examples/` are the normative source; this file states the
rules they follow so the parser and checker have one place to look.

## Lexical

- Comments: `// line` and `/* block */` (block comments nest).
- Statements end at a newline. A line continues when it ends with a binary
  operator, `,`, `(`, `[` or `{`, or when the next line starts with `.`.
- Identifiers: `[A-Za-z_][A-Za-z0-9_]*`. `_` alone is the discard pattern.
- Integer literals: `42`, `0x2A`, `1_000`. Float literals need a digit on both
  sides of the point: `1.0`, `2.5e3`.
- Strings: `"..."` with escapes `\n \t \\ \" \{ \u{1F600}`. `{expr}` inside a
  string interpolates; `\{` is a literal brace. Interpolated expressions
  cannot contain string literals (bind a `let` first).
- Keywords: `fn let var if else for in while break continue return match
  struct enum class object prop signal on tree as import extern init deinit
  override slot async await owned child weak true false null self`.

## Types

| Cute | C++ |
|------|-----|
| `Int` | `qint64` |
| `Int32` | `int` |
| `Float` | `double` |
| `Bool` | `bool` |
| `String` | `QString` |
| `[T]` | `QList<T>` |
| `[K: V]` | `QHash<K, V>` |
| `Set<T>` | `QSet<T>` |
| `T?` | `std::optional<T>` for values, nullable pointer for objects |
| `Result<T, E>` | `cute::Result<T, E>` |
| `owned T`, `child T`, `weak T?`, `T` | see ownership in `DESIGN.md` |

`Int` is 64-bit because Qt 6 container sizes are `qsizetype`. Qt APIs taking
or returning `int` convert implicitly at the call boundary; `--checked` builds
assert the value fits. Unscoped Qt enums (`Qt.DisplayRole`) compare and match
against `Int`.

## Declarations

```
import Qt.Widgets                       // makes bindings/qt6/QtWidgets.qapi visible

fn name(a: T, b: U = default) -> R { ... }
async fn name() -> R { ... }

struct Name { field: T  fn method() -> R { ... } }
enum Name { Case, Case(field: T, ...) }
class Name<T> { var field: T  init(...) { ... }  fn m() { ... } }   // ref-counted

object Name: QBase {
    prop p: T = initial                 // Q_PROPERTY with pChanged signal
    var f: T = initial                  // plain field, no signal
    owned var o: QThing? = null         // object fields need owned/child/weak
    weak var w: QThing? = null
    child var c: QThing                 // assigned in init from Thing(parent: self)
    signal s(a: T)
    init(...) { ... }                   // default: init(@parent parent: QBase? = null)
    deinit { ... }
    fn m() { ... }
    override fn virtualFromBase() { ... }
    @invokable fn callableFromQml() { ... }
    slot fn s2() { ... }
    on s(a) { ... }                     // handler for own signal
    on child.sig(x) { ... }
    tree { ... }
}
```

Members are public by default; `private` restricts to the declaring type.
Children named with `as` in a tree are readable from outside, not
reassignable.

## Statements and expressions

- `let x = e`, `var x: T = e`, `x = e`, `x += e` (on a `prop`, this calls the
  setter, which emits the change signal when the value differs).
- `if c { } else if c { } else { }`, `if let x = optional { }`.
- `for x in iterable { }`, `for i in a..b` (exclusive), `a..=b` (inclusive),
  `while c { }`, `break`, `continue`, `return e`.
- Blocks are expressions: the last expression without a trailing statement is
  the value. `if` and `match` are expressions.
- `match e { Pattern => expr  _ => expr }`. Patterns: literals, enum cases
  with bindings (`Rect(w, h)`), nested (`Err(ConfigError.Missing(p))`), `_`.
  Must be exhaustive.
- Construction: `Type(args)`. Named arguments matching `init` parameters go to
  `init`; other named arguments must name writable properties and are set
  after construction (`Node(name: "a", parent: root)`).
- Optional access: `a?.b`, `a ?? b`, force unwrap `a!` (aborts with a message
  when null).
- Errors: `Ok(v)`, `Err(e)`, `e?` (return the `Err` early), `e else { v }`.
- Closures: `|a, b| expr` or `|a| { stmts }`.
- `await e` inside `async fn`; `await obj.signal` waits for one emission.
- Operator precedence, high to low: postfix (`.` `()` `[]` `?` `!` `?.`),
  unary (`-` `!`), `* / %`, `+ -`, `..` `..=`, `< <= > >=`, `== !=`, `&&`,
  `||`, `??`, `|` (flags), assignment.

## Connections

- `on sig { }` and `on sig(a, b) { }` inside an object: context is `self`.
- `on obj.sig { }` in a free function: context is `obj`.
- `on obj.sig in ctx { }`: context is `ctx`.
- A connection closure may capture objects only if they are `self`, the
  sender, the context, or `weak`. Plain values are captured by copy. Mutable
  locals cannot be captured.
- `obj.sig.connect(closure)` returns a `Connection` value for connections that
  must be disconnected by hand.

## Trees

```
tree {
    Type as name {                      // `as name` creates a child field
        prop: expr                      // binding, re-evaluated on dependency change
        on sig(args) { ... }
        NestedType { ... }              // attached to the enclosing object
    }
}
```

The root of a `tree` is `self`. A nested object attaches through the method its
container's bindings mark `@tree_child` (`QBoxLayout.addWidget`,
`QMenu.addAction`); a layout nested directly in a widget is installed with
`setLayout`; anything else gets its container as Qt parent. A binding
expression whose value never changes (no property reads) is a one-time
assignment.

## Attributes (bindings and user code)

`@parent` (constructor parameter that sets the Qt parent), `@transfer`
(parameter takes ownership), `@owned` (return value is owned by the caller),
`@owned(deleteLater)` (owned, deleted with `deleteLater()`), `@tree_child`,
`@cpp(header: "...", name: "...")`, `@qml`, `@invokable`.

## Built-ins

`print(String)` writes a line to stdout. `abs`, `min`, `max`. On `[T]` and ranges:
`map`, `filter`, `sorted`, `contains`, and every `QList` method. `[String]`
also has every `QStringList` method (`join`). `sleep(ms)` inside `async fn`.
