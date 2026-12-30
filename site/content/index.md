---
title: Write Qt apps in a language made for Qt
summary: Cute is a small language for Qt 6 that compiles to C++20, with properties, signals, widget trees and bindings in the syntax and ownership checks in the compiler.
---

<div class="hero">
<div class="opening">
<div>
<h1>Write Qt apps in a language made for Qt</h1>
<p class="lead">In Cute, properties, signals, widget trees and bindings are part of the language. It compiles to C++20 and builds with CMake, and many null and ownership mistakes become compile errors.</p>
<p class="actions"><a class="go" href="tour/01-hello.md">Take the tour</a> <a href="install.md">Install it</a> <a href="features/09-next-to-cpp.md">Compare it with C++</a></p>
</div>
<div class="demo">

```cute
import Qt.Widgets

object Counter: QWidget {
    prop count: Int = 0

    tree {
        QVBoxLayout {
            QLabel { text: "Count: {count}" }
            QPushButton {
                text: "Increment"
                enabled: count < 3
                on clicked { count += 1 }
            }
        }
    }
}

fn main(args: [String]) -> Int {
    let app = QApplication(args)
    let window = Counter()
    window.show()
    app.exec()
}
```

<div class="stage">

![The window of this program: a label reading Count: 3 above an Increment button that is greyed out](img/tour-binding.png)

</div>
</div>
</div>
</div>

<section>

## Caught before the program runs

These three programs do not compile. The messages are what `cutec`, the
compiler, prints.

<div class="mistake">
<div>

### A value that may be missing

Looking up a key can find nothing, so the result is an `Int?`. You decide what
happens then, for example with `ages["Bob"] ?? 0`.

</div>
<div>

```cute error
fn main() {
    let ages = ["Ada": 36]
    let age: Int = ages["Bob"]
    print("{age + 1}")
}
```

```text
main.cute:3:20: error: expected `Int`, found `Int?`
  3 |     let age: Int = ages["Bob"]
    |                    ^^^^^^^^^^^
```

</div>
</div>

<div class="mistake">
<div>

### An object given away

Every object has one owner. Once `latest` owns the report, the name `report` is
used up.

</div>
<div>

```cute error
object Report: QObject {
    prop title: String = "Sales"
}

object Archive: QObject {
    owned var latest: Report? = null

    fn store(report: owned Report) {
        latest = report
        print("stored {report.title}")
    }
}
```

```text
main.cute:10:24: error: `report` was moved and can no longer be used
  10 |         print("stored {report.title}")
     |                        ^^^^^^
```

</div>
</div>

<div class="mistake">
<div>

### A case nobody handled

Add a case to an enum, and the compiler lists every `match` that does not know
it yet.

</div>
<div>

```cute error
enum Download {
    Waiting
    Running(percent: Int)
    Failed(reason: String)
}

fn label(d: Download) -> String {
    match d {
        Download.Waiting => "waiting"
        Download.Running(p) => "{p}%"
    }
}
```

```text
main.cute:8:11: error: match is not exhaustive: missing `Failed(_)`
  8 |     match d {
    |           ^
```

</div>
</div>

</section>

<section>

## Ten desktop apps, all written in Cute

They were written to find out where the language falls short. Each one is in the
repository with its tests, and starts with `make run`.

<div class="gallery">
<a href="apps/03-gitview.md"><img src="img/app-gitview-changes.png" alt="The git client with a file selected and its changed lines in red and green"><strong>Git client</strong>Stages single hunks and draws the history as a graph.</a>
<a href="apps/07-logview.md"><img src="img/app-logview.png" alt="The log viewer with a search word marked and a chart of lines per minute"><strong>Log viewer</strong>Reads large files in background jobs.</a>
<a href="apps/01-diagram.md"><img src="img/app-diagram.png" alt="A flow chart of an order process with one box selected"><strong>Diagram editor</strong>Connectors stay attached when shapes move.</a>
<a href="apps/05-ledger.md"><img src="img/app-ledger-report.png" alt="A chart of income and spending by month"><strong>Personal ledger</strong>Budgets, reports and recurring payments.</a>
<a href="apps/02-editor.md"><img src="img/app-editor.png" alt="The text editor in dark colours with a search bar"><strong>Text editor</strong>Tabs, syntax colours, search in files.</a>
</div>

[See all ten apps](apps/index.md)

</section>

<section>
<div class="start">

## Try it on Linux

<div>

You need Rust, CMake, Ninja, a C++20 compiler and Qt 6. The
[install page](install.md) has the packages and a first project.

Cute is an alpha. It has been tested with Qt 6.10.2, GCC 15 and Clang 21, the
language may still change, and the [known limits](reference/27-known-limits.md)
are written down. Do not use it for production work yet.

</div>

```sh
git clone https://github.com/xmonader/cutelang
cd cutelang
make build
make install PREFIX=$HOME/.local
```

</div>
</section>
