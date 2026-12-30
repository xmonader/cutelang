# Cute tutorial: a to-do list

This tutorial builds a to-do list desktop app, one step at a time. You need to
know a little programming. You do not need to know Qt or Cute.

Cute is a language for Qt, the C++ toolkit for desktop programs. The compiler,
`cutec`, reads `.cute` files and writes C++20 that uses Qt 6. CMake then builds
the C++ into a program. You write Cute, and Qt does the window drawing, the file
access and the event loop.

Each step gives the complete program or the exact change, the command that runs
it, and the output it prints. The programs are in
`docs/samples`, and the test suite checks that the text here matches those files.

Install Cute first. `INSTALL.md` describes how.

## 1. Hello, world

A Cute program is a set of `.cute` files and a `CMakeLists.txt` that lists them.
The program starts in `fn main`. A function is declared with `fn`, and `print`
writes one line of text to the screen.

Create a folder `todo` with this `CMakeLists.txt`:

```cmake
cmake_minimum_required(VERSION 3.21)
project(todo LANGUAGES CXX)
find_package(Cute REQUIRED)
find_package(Qt6 6.5 REQUIRED COMPONENTS Core)
qt_standard_project_setup()
qt_add_executable(todo)
cute_target_sources(todo main.cute)
target_link_libraries(todo PRIVATE Qt6::Core)
```

`find_package(Cute)` loads the Cute support for CMake. `cute_target_sources`
adds a `.cute` file to the program. `Qt6::Core` is the part of Qt with the text,
file and event loop types. Later chapters add more Qt modules.

Put this in `main.cute`:

```cute sample=t01_hello
fn main() {
    print("Hello from Cute")
}
```

Build and run it from the `todo` folder:

```sh
cmake -S . -B build
cmake --build build
./build/todo
```

The first command configures the build in the `build` folder. The second one
compiles the Cute file and links the program.

If CMake says that it cannot find `Cute`, tell it where Cute is installed. For an
install in `~/.local`:

```sh
cmake -S . -B build -DCMAKE_PREFIX_PATH=$HOME/.local
```

The program prints:

```text output=t01_hello
Hello from Cute
```

### Exercise 1.1

Print two lines, `Hello from Cute` and then `Second line`.

Solution:

```cute sample=ex_t01_1
// Exercise: print two lines, one after the other.
fn main() {
    print("Hello from Cute")
    print("Second line")
}
```

```text output=ex_t01_1
Hello from Cute
Second line
```

## 2. Values and variables

`let` makes a name for a value that does not change. `var` makes a name that you
can change. Both can have a type after a colon, as in `let name: String`. When
the type is clear from the value, you can leave it out.

The types you need first:

- `Int` is a whole number.
- `Float` is a number with a fraction, such as `2.5`.
- `Bool` is `true` or `false`.
- `String` is text.

Text can contain `{name}`. Cute puts the value of the expression inside the
braces into the text. This is called interpolation.

A `String?` is a text that may be `null`, which means there is no text. The
question mark marks the type as nullable. `??` gives the value on its left, or
the value on its right when the left side is `null`. `if let n = note` runs its
block only when `note` is not `null`, and `n` holds the text inside it.

```cute sample=t02_values
fn main() {
    let name: String = "Ada"
    var count = 0
    count += 1
    print("Hello, {name}! count = {count}")

    let ratio = 2.5
    print("ratio doubled = {ratio * 2.0}")

    let done = count > 0 && ratio > 1.0
    print("done = {done}")

    var note: String? = null
    print("note = {note ?? "none"}")
    note = "remember milk"
    if let n = note {
        print("note = {n}")
    }
}
```

```text output=t02_values
Hello, Ada! count = 1
ratio doubled = 5
done = true
note = none
note = remember milk
```

The line `ratio doubled = 5` shows that a `Float` with a whole value prints
without the point: the value is `5.0`, and it prints as `5`.

### Exercise 2.1

How many minutes are in 2.5 hours? Use a `Float` for the hours and print a whole
number of minutes.

Solution:

```cute sample=ex_t02_1
// Exercise: how many minutes are in 2.5 hours, as a whole number.
fn main() {
    let hours = 2.5
    let minutes = Int(hours * 60.0)
    print("{minutes} minutes")
}
```

```text output=ex_t02_1
150 minutes
```

### Exercise 2.2

Keep a counter in a `var` and print it inside a loop over two names.

Solution:

```cute sample=ex_t02_2
// Exercise: a counter that changes in a loop.
fn main() {
    var greeted = 0
    for name in ["Ada", "Grace"] {
        greeted += 1
        print("Hello, {name}! ({greeted})")
    }
}
```

```text output=ex_t02_2
Hello, Ada! (1)
Hello, Grace! (2)
```

## 3. Functions

A function takes parameters and returns a value. The result type comes after
`->`. The last expression of a function is its result, so `return` is only needed
to leave early. A parameter can have a default value, such as `b: Int = 10`,
which callers may leave out.

```cute sample=t03_functions
fn greet(name: String) -> String {
    "Hello, {name}!"
}

fn add(a: Int, b: Int = 10) -> Int {
    a + b
}

fn main() {
    print(greet("Ada"))
    print("{add(1, 2)} {add(5)}")
}
```

```text output=t03_functions
Hello, Ada!
3 15
```

### Exercise 3.1

Write `shout(text: String) -> String` that returns the text in upper case with
an exclamation mark added.

Solution:

```cute sample=ex_t03_1
// Exercise: a function that shouts.
fn shout(text: String) -> String {
    text.toUpper() + "!"
}

fn main() {
    print(shout("buy milk"))
    print(shout("done"))
}
```

```text output=ex_t03_1
BUY MILK!
DONE!
```

## 4. Lists and maps

A list holds many values of one type. `[String]` is a list of texts, and `[1, 2]`
is a list literal. `append` adds at the end. `size()` counts the elements. The
index in brackets starts at 0. A `for` loop visits each element in order, and
`0..n` is a range that stops before `n`.

A map stores values by key. `[String: Int]` is a map from texts to numbers. You
set a key with `ages["Grace"] = 85`, and read it with `ages["Grace"]`, which is
`null` when the key is missing. `value(key, default)` reads a key and gives the
default when it is missing.

`filter` gives a new list with the elements for which the function returns
`true`. `sorted()` gives a sorted copy. `join` puts the texts of a list together
with a separator between them.

```cute sample=t04_lists
fn main() {
    var tasks: [String] = ["buy milk", "write report"]
    tasks.append("call Sam")
    print("{tasks.size()} tasks, first: {tasks[0]}")

    for t in tasks {
        print("- {t}")
    }
    for i in 0..tasks.size() {
        print("{i + 1}. {tasks[i]}")
    }

    var ages: [String: Int] = ["Ada": 36]
    ages["Grace"] = 85
    print("Grace is {ages["Grace"] ?? 0}")
    print("Linus is {ages.value("Linus", -1)}")

    let calls = tasks.filter(|t| t.startsWith("c"))
    print("{calls.size()} start with c")
    print(tasks.sorted().join(", "))
}
```

```text output=t04_lists
3 tasks, first: buy milk
- buy milk
- write report
- call Sam
1. buy milk
2. write report
3. call Sam
Grace is 85
Linus is -1
1 start with c
buy milk, call Sam, write report
```

### Exercise 4.1

Print the tasks with more than eight characters, and how many there are.

Solution:

```cute sample=ex_t04_1
// Exercise: the tasks with more than 8 characters.
fn main() {
    let tasks = ["buy milk", "write the quarterly report", "call Sam"]
    let long = tasks.filter(|t| t.length() > 8)
    for t in long {
        print("long: {t}")
    }
    print("{long.size()} long tasks out of {tasks.size()}")
}
```

```text output=ex_t04_1
long: write the quarterly report
1 long tasks out of 3
```

## 5. Structs and enums

A `struct` groups named fields into one value. Fields have types and can have
defaults. A `fn` inside a struct is a method, and it reads the fields by name.

`tasks[0].done = true` changes the field of a list element in place.

An `enum` lists the possible cases of a value. A case can hold data, such as
`NoStatus(line: String)`. `match` picks the case that a value is in, and it
must cover every case. A `match` that misses a case is a compile error.

```cute sample=t05_structs
struct Task {
    title: String
    done: Bool = false

    fn label() -> String {
        if done {
            "[x] {title}"
        } else {
            "[ ] {title}"
        }
    }
}

enum Filter {
    All
    Open
    Finished
}

fn visible(task: Task, filter: Filter) -> Bool {
    match filter {
        All => true
        Open => !task.done
        Finished => task.done
    }
}

fn main() {
    var tasks = [Task(title: "buy milk"), Task(title: "write report")]
    tasks[0].done = true
    for t in tasks {
        print(t.label())
    }
    for t in tasks {
        if visible(t, Filter.Finished) {
            print("finished: {t.title}")
        }
    }
    print("open tasks: {tasks.filter(|t| visible(t, Filter.Open)).size()}")
}
```

```text output=t05_structs
[x] buy milk
[ ] write report
finished: buy milk
open tasks: 1
```

### Exercise 5.1

Write `countDone(tasks: [Task]) -> Int`, and print how many of three tasks are
done.

Solution:

```cute sample=ex_t05_1
// Exercise: a function that counts the finished tasks.
struct Task {
    title: String
    done: Bool = false
}

fn countDone(tasks: [Task]) -> Int {
    tasks.filter(|t| t.done).size()
}

fn main() {
    let tasks = [Task(title: "buy milk", done: true), Task(title: "call Sam"), Task(title: "write report", done: true)]
    print("{countDone(tasks)} of {tasks.size()} done")
}
```

```text output=ex_t05_1
2 of 3 done
```

## 6. Errors as values

A failure that the caller should handle is a value in Cute. A function that can
fail returns a `Result<T, E>`. `Ok(value)` is the success, and `Err(error)` is the failure.
The caller decides what to do.

- `match` handles both cases.
- `e?` inside a function that returns a `Result` gives the `Err` back to the
  caller, and otherwise gives the value.
- `e else { fallback }` gives the value, or the fallback when `e` is an `Err`.

```cute sample=t06_errors
struct Task {
    title: String
    done: Bool = false

    fn label() -> String {
        if done {
            "[x] {title}"
        } else {
            "[ ] {title}"
        }
    }
}

enum ParseError {
    MissingStatus(line: String)
    UnknownStatus(word: String)
}

fn parseTask(line: String) -> Result<Task, ParseError> {
    let parts = line.split("|")
    if parts.size() != 2 {
        return Err(ParseError.MissingStatus(line))
    }
    let title = parts[0].trimmed()
    let status = parts[1].trimmed()
    if status == "done" {
        return Ok(Task(title: title, done: true))
    }
    if status == "open" {
        return Ok(Task(title: title))
    }
    Err(ParseError.UnknownStatus(status))
}

fn describe(line: String) -> String {
    match parseTask(line) {
        Ok(task) => task.label()
        Err(ParseError.MissingStatus(text)) => "no status in: {text}"
        Err(ParseError.UnknownStatus(word)) => "unknown status: {word}"
    }
}

fn titleOf(line: String) -> Result<String, ParseError> {
    let task = parseTask(line)?
    Ok(task.title)
}

fn main() {
    print(describe("buy milk|done"))
    print(describe("walk dog"))
    print(describe("pay rent|later"))
    print(titleOf("call Sam|open") else { "untitled" })
    print(titleOf("bad") else { "untitled" })
}
```

```text output=t06_errors
[x] buy milk
no status in: walk dog
unknown status: later
call Sam
untitled
```

### Exercise 6.1

Write `parseCount(text: String) -> Result<Int, String>` that fails when the text
is not a number. Use `else` to give 0 for a failure.

Solution:

```cute sample=ex_t06_1
// Exercise: a count that must be a number, with a fallback.
fn parseCount(text: String) -> Result<Int, String> {
    let n = text.toInt()
    if n == null {
        return Err("not a number: {text}")
    }
    Ok(n!)
}

fn main() {
    let a: Int = parseCount("3") else { 0 }
    let b: Int = parseCount("three") else { 0 }
    print("a = {a}, b = {b}")
    match parseCount("x7") {
        Ok(n) => print("count {n}")
        Err(message) => print(message)
    }
}
```

```text output=ex_t06_1
a = 3, b = 0
not a number: x7
```

## 7. Objects with properties and signals

So far every value has been a plain value. A window, a button or a list that
shows the user something is an object. In Cute an `object` is a Qt object, and
it derives from a Qt class. `object TaskList: QObject` declares an object that
derives from `QObject`, the base class of all Qt objects.

Two words matter here.

- A property is a field whose changes can be seen. `prop count: Int = 0` is a
  property. When `count` changes, Qt sends a signal named `countChanged`.
- A signal is a message that an object sends when something happens. `signal
  added(title: String)` declares one. You send it by calling it, as in
  `added(title)`. Code that wants the message writes a handler with `on`.

A handler runs when the signal is sent. `on list.added(title) { ... }` runs
its block with the title that was sent, and `on list.countChanged { ... }` runs
when `count` changes.

```cute sample=t07_object
// A QObject with a property and a signal.

object TaskList: QObject {
    prop count: Int = 0
    signal added(title: String)

    fn add(title: String) {
        count += 1
        added(title)
    }
}

fn main() {
    let list = TaskList()
    on list.added(title) {
        print("added: {title}")
    }
    on list.countChanged {
        print("count is now {list.count}")
    }
    list.add("buy milk")
    list.add("write report")
    print("total: {list.count}")
}
```

```text output=t07_object
count is now 1
added: buy milk
count is now 2
added: write report
total: 2
```

The count changes before the signal `added` is sent, so the first output line
comes from `countChanged`.

### Exercise 7.1

Add a second signal, `emptied`, that `clear()` sends. Print a line from its
handler.

Solution:

```cute sample=ex_t07_1
// Exercise: a second signal, emitted when the list is emptied.
object TaskList: QObject {
    prop count: Int = 0
    signal added(title: String)
    signal emptied()

    fn add(title: String) {
        count += 1
        added(title)
    }

    fn clear() {
        count = 0
        emptied()
    }
}

fn main() {
    let list = TaskList()
    on list.emptied {
        print("the list is empty now")
    }
    list.add("buy milk")
    list.clear()
    print("count {list.count}")
}
```

```text output=ex_t07_1
the list is empty now
count 0
```

## 8. A window with widgets and layouts

A widget is a visible control: a button, a text box, a label or a list. A layout
arranges widgets in rows (`QHBoxLayout`) or columns (`QVBoxLayout`). A layout can
hold other layouts.

In a `tree` block you write the widgets as nested blocks. `QLineEdit as input`
makes a text box, and the name after `as` becomes a field of the window, so
`input.text` reads what the user typed. Each widget is a child of the window.
The parent is the object that owns a child, and Qt deletes the children when
the parent goes away, so the window does not delete its buttons itself.

`placeholderText: "..."` sets a property of the widget. `on clicked { add() }`
is a handler: when the button sends `clicked`, the block calls `add`.

Widgets are in another part of Qt. In `CMakeLists.txt`, change `Core` to `Widgets`
in two lines:

```cmake
find_package(Qt6 6.5 REQUIRED COMPONENTS Widgets)
target_link_libraries(todo PRIVATE Qt6::Widgets)
```

The window in this chapter has one check that does not need a screen. Run with
`--selftest`, and the program adds items through the same buttons a user would
press, then prints what it found, and exits: `./build/todo --selftest`. Without
the flag, `./build/todo` opens the window.

```cute sample=t08_window
import Qt.Widgets

object TaskWindow: QWidget {
    prop remaining: Int = 0

    tree {
        QVBoxLayout {
            QHBoxLayout {
                QLineEdit as input {
                    placeholderText: "What needs doing?"
                    on returnPressed { add() }
                }
                QPushButton as addButton {
                    text: "Add"
                    on clicked { add() }
                }
            }
            QListWidget as list {
            }
            QLabel as status {
                text: "{remaining} left"
            }
        }
    }

    fn add() {
        let title = input.text.trimmed()
        if title.isEmpty() {
            return
        }
        list.addItem(title)
        input.clear()
        remaining += 1
    }
}

fn main(args: [String]) -> Int {
    let app = QApplication(args)
    let w = TaskWindow()
    if args.contains("--selftest") {
        for t in ["buy milk", " ", "write report"] {
            w.input.text = t
            w.addButton.click()
        }
        print("items: {w.list.count}, status: {w.status.text}")
        return 0
    }
    w.show()
    app.exec()
}
```

```text output=t08_window
items: 2, status: 2 left
```

The `TaskWindow` object has a `prop remaining`. The status label reads it through
the binding `text: "{remaining} left"`, so the label changes when the number
changes.

### Exercise 8.1

Add a Clear button that empties the list and resets the count.

Solution:

```cute sample=ex_t08_1
// Exercise: a Clear button that empties the list and the count.
import Qt.Widgets

object TaskWindow: QWidget {
    prop remaining: Int = 0

    tree {
        QVBoxLayout {
            QHBoxLayout {
                QLineEdit as input {
                    placeholderText: "What needs doing?"
                    on returnPressed { add() }
                }
                QPushButton as addButton {
                    text: "Add"
                    on clicked { add() }
                }
                QPushButton as clearButton {
                    text: "Clear"
                    on clicked { clear() }
                }
            }
            QListWidget as list {
            }
            QLabel as status {
                text: "{remaining} left"
            }
        }
    }

    fn add() {
        let title = input.text.trimmed()
        if title.isEmpty() {
            return
        }
        list.addItem(title)
        input.clear()
        remaining += 1
    }

    fn clear() {
        list.clear()
        remaining = 0
    }
}

fn main(args: [String]) -> Int {
    let app = QApplication(args)
    let w = TaskWindow()
    if args.contains("--selftest") {
        w.input.text = "buy milk"
        w.addButton.click()
        w.input.text = "call Sam"
        w.addButton.click()
        w.clearButton.click()
        print("items: {w.list.count}, status: {w.status.text}")
        return 0
    }
    w.show()
    app.exec()
}
```

```text output=ex_t08_1
items: 0, status: 0 left
```

## 9. Saving and loading

The to-do list must survive a restart, so it goes into a file. This chapter moves
the tasks into an object, `TaskStore`, that reads the file when it starts and
writes it after each change. The window only shows the store.

The file holds one line per task, such as `buy milk|open`. The store reads a
line with `parseLine`, which is `parseTask` from chapter 6 under a new name.

Some new points in the code:

- `QFile(path)` names a file. `file.open(QIODevice.ReadOnly | QIODevice.Text)`
  opens it, and returns `false` when that fails, for example when the file does
  not exist yet.
- `QSaveFile(path)` writes a file in one step. The new text replaces the old file
  only when `commit()` is called and everything was written, so a crash or a full
  disk leaves the old file as it was. `commit()` returns `false` when it failed.
- `title.replace("|", "/")` changes the text in place. A `|` in a title would
  otherwise be read as the start of the status, and the task would be skipped
  at the next start.
- `owned let store: TaskStore` is a field that the window owns. Owning means
  that the window deletes the store when the window goes away. `init` receives
  the store with `owned` too, so the store passes from its creator to the
  window.
- `init(...)` runs when an object is created, and sets the fields. In
  `self.store = store` the name after `self.` is the field, and the other one is
  the parameter. The parameter gives its object to the field and is empty
  afterwards, so the next line says `self.store` again.
- `text: "{store.remaining} left"` follows the store: when `remaining` changes,
  Cute sets the text of the label again.

The store writes the file in `commit`, which `add` and `complete` call. The
handler `on self.store.changed { refresh() }` fills the list again after each
change.

```cute sample=t09_app
// The to-do app: tasks are kept in a file and shown in a window.

import Qt.Widgets

struct Task {
    title: String
    done: Bool = false

    fn label() -> String {
        if done {
            "[x] {title}"
        } else {
            "[ ] {title}"
        }
    }
}

enum LineError {
    NoStatus(line: String)
    UnknownStatus(word: String)
}

fn parseLine(line: String) -> Result<Task, LineError> {
    let parts = line.split("|")
    if parts.size() != 2 {
        return Err(LineError.NoStatus(line))
    }
    let title = parts[0].trimmed()
    let status = parts[1].trimmed()
    if status == "done" {
        return Ok(Task(title: title, done: true))
    }
    if status == "open" {
        return Ok(Task(title: title))
    }
    Err(LineError.UnknownStatus(status))
}

object TaskStore: QObject {
    prop remaining: Int = 0
    signal changed()
    let path: String
    var tasks: [Task] = []

    init(path: String) {
        self.path = path
        load()
    }

    fn add(name: String) {
        var title = name
        title.replace("|", "/")     // `|` separates title and status in the file
        tasks.append(Task(title: title))
        commit()
    }

    fn complete(index: Int) {
        tasks[index].done = true
        commit()
    }

    fn commit() {
        remaining = tasks.filter(|t| !t.done).size()
        if !save() {
            print("could not save {path}")
        }
        changed()
    }

    fn save() -> Bool {
        let file = QSaveFile(path)
        if !file.open(QIODevice.WriteOnly | QIODevice.Text) {
            return false
        }
        var text = ""
        for t in tasks {
            let status = if t.done { "done" } else { "open" }
            text += "{t.title}|{status}\n"
        }
        file.write(text.toUtf8())
        file.commit()
    }

    fn load() {
        let file = QFile(path)
        if !file.open(QIODevice.ReadOnly | QIODevice.Text) {
            return          // no file yet: nothing to load
        }
        for line in String.fromUtf8(file.readAll()).split("\n", Qt.SkipEmptyParts) {
            match parseLine(line) {
                Ok(task) => tasks.append(task)
                Err(LineError.NoStatus(text)) => print("skipped, no status: {text}")
                Err(LineError.UnknownStatus(word)) => print("skipped, unknown status: {word}")
            }
        }
        remaining = tasks.filter(|t| !t.done).size()
    }
}

object TaskWindow: QWidget {
    owned let store: TaskStore

    tree {
        QVBoxLayout {
            QHBoxLayout {
                QLineEdit as input {
                    placeholderText: "What needs doing?"
                    on returnPressed { add() }
                }
                QPushButton as addButton {
                    text: "Add"
                    on clicked { add() }
                }
            }
            QListWidget as list {
                on itemDoubleClicked(item) { store.complete(list.row(item)) }
            }
            QLabel as status {
                text: "{store.remaining} left"
            }
        }
    }

    init(store: owned TaskStore) {
        self.store = store
        on self.store.changed { refresh() }
        refresh()
    }

    fn refresh() {
        list.clear()
        for t in store.tasks {
            list.addItem(t.label())
        }
    }

    fn add() {
        let title = input.text.trimmed()
        if title.isEmpty() {
            return
        }
        store.add(title)
        input.clear()
    }
}

fn main(args: [String]) -> Int {
    let app = QApplication(args)
    let w = TaskWindow(store: TaskStore(path: "todo.txt"))
    if args.contains("--selftest") {
        w.input.text = "buy milk"
        w.addButton.click()
        w.input.text = "write report"
        w.addButton.click()
        w.store.complete(0)
        print("items: {w.list.count}, status: {w.status.text}")
        let again = TaskWindow(store: TaskStore(path: "todo.txt"))
        print("reloaded: {again.list.count} items, status: {again.status.text}")
        return 0
    }
    w.show()
    app.exec()
}
```

Run it with `--selftest`. The program creates a `todo.txt` file in the folder it
runs in:

```text output=t09_app
items: 2, status: 1 left
reloaded: 2 items, status: 1 left
```

The `reloaded` line comes from a second window that reads the same file, so it
shows what the file held.

### Exercise 9.1

Show the number of finished tasks in the status line, as well as the number
left. A binding can read only values that announce a change, so give `TaskStore`
a second property next to `remaining`:

```cute
    prop finished: Int = 0
```

Set it at the end of `load` and in `commit`, on the line after `remaining = ...`:

```cute
        finished = tasks.size() - remaining
```

Then change the label:

```cute
                text: "{store.remaining} left, {store.finished} done"
```

The `--selftest` output then reads `items: 2, status: 1 left, 1 done`.

## 10. Tests

A test checks that code does what you expect, and you can run it again after
every change. A test file is a `.cute` file with `test` blocks. The file
`test/todo_test.cute` tests the store from chapter 9:

```cute sample=t09_app_test
test "a task added and completed is saved and loaded again" {
    let path = "{Test.tempDir()}/todo.txt"
    let store = TaskStore(path: path)
    store.add("buy milk")
    store.add("write report")
    store.complete(0)
    assert store.remaining == 1
    let again = TaskStore(path: path)
    assert again.tasks.size() == 2
    assert again.tasks[0].done
    assert again.tasks[1].title == "write report"
}

test "a title with the separator in it is not lost" {
    let path = "{Test.tempDir()}/todo.txt"
    let store = TaskStore(path: path)
    store.add("tea | coffee")
    let again = TaskStore(path: path)
    assert again.tasks.size() == 1
    assert again.tasks[0].title == "tea / coffee"
}

test "a bad line in the file is skipped and the others load" {
    let path = "{Test.tempDir()}/todo.txt"
    let file = QFile(path)
    assert file.open(QIODevice.WriteOnly | QIODevice.Text)
    file.write("no status here\nbuy milk|open\n".toUtf8())
    file.close()
    let store = TaskStore(path: path)
    assert store.tasks.size() == 1
    assert store.tasks[0].label() == "[ ] buy milk"
}
```

`assert` ends the test as failed when its condition is false. The tests start in
a folder that the test makes, with `Test.tempDir()`, so they do not touch your
`todo.txt`.

Connect the test file in `CMakeLists.txt`. `enable_testing()` turns on CTest, the
test runner that comes with CMake, and `cute_add_test` builds the test file into
a program and registers its tests:

```cmake
cmake_minimum_required(VERSION 3.21)
project(todo LANGUAGES CXX)
find_package(Cute REQUIRED)
find_package(Qt6 6.5 REQUIRED COMPONENTS Widgets)
qt_standard_project_setup()
enable_testing()
qt_add_executable(todo)
cute_target_sources(todo main.cute)
target_link_libraries(todo PRIVATE Qt6::Widgets)
cute_add_test(todo TARGET todo FILES test/todo_test.cute)
```

`make test` is the command for the whole project. Add a `Makefile` next to
`CMakeLists.txt`. Each line that starts with a tab belongs to the target above
it:

```make
.PHONY: build run test

build:
	cmake -S . -B build
	cmake --build build

run: build
	./build/todo

test: build
	cmake --build build --target check
```

Run `make test`. The output below is cut to the lines that show the tests:

```text
1/3 Test #1: todo.todo_test.a_task_added_and_completed_is_saved_and_loaded_again ....   Passed    0.05 sec
2/3 Test #2: todo.todo_test.a_title_with_the_separator_in_it_is_not_lost ............   Passed    0.04 sec
3/3 Test #3: todo.todo_test.a_bad_line_in_the_file_is_skipped_and_the_others_load ...   Passed    0.04 sec

100% tests passed, 0 tests failed out of 3
```

When a test fails, CTest prints the assertion. This is the output when the test
expects `store.remaining == 2` and the store has 1:

```text
FAIL!  : CuteTests::a_task_added_and_completed_is_saved_and_loaded_again() assert store.remaining == 2
   left:  1
   right: 2
   Loc: [<project>/test/todo_test.cute(7)]
```

The `Loc` line shows the path of the test file. The output above has the path
replaced by `<project>`.

### Exercise 10.1

Add a test that a store for a file that does not exist has no tasks. Add this
block to `test/todo_test.cute`:

```cute
test "a file that does not exist gives no tasks" {
    let store = TaskStore(path: "{Test.tempDir()}/missing.txt")
    assert store.tasks.size() == 0
}
```

`make test` then lists four tests, and all four pass.

## 11. Errors you will meet

Most first errors in Cute fall into a few groups: who owns an object, when an
object is deleted, and whether a value can be `null`. Each example below is a
program that does not compile or stops while it runs. The messages are the ones
`cutec` printed. The file names in them are the names of the sample files.

Three words mark who deletes an object.

- `owned` means the variable or field deletes the object when it goes away.
  A new object goes into an `owned` place.
- `child` means the parent deletes the object. A child field is made with
  `parent: self`.
- `weak` means a reference that does not keep the object alive. It reads `null`
  after the object is gone.

A plain name, with none of these words, borrows the object. Someone else deletes
it, and the name is only a way to reach it.

### An object field needs an owner

A field that holds an object must say who deletes it:

```cute sample=t11_owner_field
object TaskList: QObject {
    prop count: Int = 0
}

object Board: QObject {
    var list: TaskList = TaskList()
}

fn main() {
    let b = Board()
    print("{b.list.count}")
}
```

```text error=t11_owner_field
t11_owner_field.cute:6:9: error: object-typed field needs `owned`, `child` or `weak`
  6 |     var list: TaskList = TaskList()
    |         ^^^^
```

Write `owned var list: TaskList = TaskList()` for the field. That version
compiles, and its program prints `0`.

### A function cannot return a borrowed new object

A new object made in a function is deleted when the function ends, so the
result cannot be a borrowed reference to it:

```cute sample=t11_return_new
object TaskList: QObject {
    prop count: Int = 0
}

fn make() -> TaskList {
    TaskList()
}

fn main() {
    let l = make()
    print("{l.count}")
}
```

```text error=t11_return_new
t11_return_new.cute:6:5: error: returns a borrowed reference to a new object, which is deleted at the end of its scope
  6 |     TaskList()
    |     ^^^^^^^^^^
```

Write `fn make() -> owned TaskList` and return `TaskList()` from it. The caller
then owns the list. That version compiles, and its program prints `0`.

### A child field needs a parent

A `child` field has to be made with the object as its parent:

```cute sample=t11_child
object TaskList: QObject {
    prop count: Int = 0
}

object Board: QObject {
    child var list: TaskList
    init() {
        list = TaskList()
    }
}

fn main() {
    let b = Board()
    print("{b.list.count}")
}
```

```text error=t11_child
t11_child.cute:8:16: error: a `child` field can only hold an object created with `parent: self`
  8 |         list = TaskList()
    |                ^^^^^^^^^^
```

Write `list = TaskList(parent: self)`.

### A new object stored in a variable

An object made in one statement is deleted at the end of that statement, unless
a `let` keeps it. This program assigns it to a variable without a `let`:

```cute sample=t11_kept
object Item: QObject {
    prop name: String = ""
}

fn main() {
    var kept: Item? = null
    kept = Item(name: "kept")
    print("{kept?.name}")
}
```

```text error=t11_kept
t11_kept.cute:7:12: error: `kept` would refer to a new object, which is deleted at the end of its statement; keep it in a `let` first
  7 |     kept = Item(name: "kept")
    |            ^^^^^^^^^^^^^^^^^^
t11_kept.cute:8:13: error: `kept?.name` may be null
  8 |     print("{kept?.name}")
    |             ^^^^^^^^^^
```

Store the object in a `let` first, and then assign the name:

```cute
    var kept: Item? = null
    let item = Item(name: "kept")
    kept = item
```

The compiler still reports `kept?.name` as possibly `null`, because `kept` is
nullable. Writing `print("{kept?.name ?? "none"}")` answers that, and that version
prints `kept`.

### Null means no value

A `String?` can be `null`, so calling a method on it is an error until the
program checks it:

```cute sample=t11_null
fn main() {
    var note: String? = null
    print(note.length())
}
```

```text error=t11_null
t11_null.cute:3:11: error: `note` may be null
  3 |     print(note.length())
    |           ^^^^
t11_null.cute:3:11: error: expected `String`, found `Int`
  3 |     print(note.length())
    |           ^^^^^^^^^^^^^
```

There are two mistakes in one line. `note` may be `null`, and `print` takes a
`String` while `length()` gives an `Int`. Write `print("{note?.length() ?? 0}")` for a number that is `0` when
`note` is `null`. That version prints `0`.

### A name cannot be used after it was given away

Passing an `owned` value to a function or a field gives it away. This program
stores the parameter `s` in a field, and then reads `s` again:

```cute sample=t11_moved
object Store: QObject {
    prop count: Int = 0
}

object Window: QObject {
    owned var store: Store? = null

    init(s: owned Store) {
        store = s
        print("{s.count}")
    }
}

fn main() {
    let w = Window(s: Store())
    print("{w.store!.count}")
}
```

```text error=t11_moved
t11_moved.cute:10:17: error: `s` was moved and can no longer be used
  10 |         print("{s.count}")
     |                 ^
```

Read what you need from `s` before the store moves into the field. The fixed
version reads `s.count` first, then stores `s`, and its program prints `0` twice.

### A binding needs an object that stays the same

A binding is a property that is recomputed when the values it reads change. This
label reads `store.remaining`, but `store` is a `var`, so the window could get
another store, and the label would not notice:

```cute sample=t11_binding
import Qt.Widgets

object Store: QObject {
    prop remaining: Int = 0
}

object Window: QWidget {
    owned var store: Store = Store()

    tree {
        QLabel as status {
            text: "{store.remaining} left"
        }
    }
}

fn main(args: [String]) {
    let app = QApplication(args)
    let w = Window()
    print(w.status.text)
}
```

```text error=t11_binding
t11_binding.cute:12:21: error: binding reads `store`, which has no change signal
  12 |             text: "{store.remaining} left"
     |                     ^^^^^
t11_binding.cute:12:21: error: binding reads `store.remaining` through a reference that can change
  12 |             text: "{store.remaining} left"
     |                     ^^^^^^^^^^^^^^^
```

Write `owned let store: Store = Store()`. A `let` field keeps its object, so the
binding is allowed, and the program prints `0 left`.

### A weak reference reads null after its object is gone

This program keeps a weak reference to an item that a block deletes. The
block ends, the item is deleted, and the reference reads `null`. Using `!` on
`null` stops the program with a message:

```cute sample=t11_weak
// An object that goes away while a weak reference still points at it.

object Item: QObject {
    prop name: String = ""

    deinit {
        print("gone {name}")
    }
}

object Holder: QObject {
    weak var seen: Item? = null
}

fn main() {
    let holder = Holder()
    {
        let item = Item(name: "buy milk")
        holder.seen = item
        print("inside: {holder.seen != null}")
    }
    print("after: {holder.seen != null}")
    print(holder.seen!.name)
    print("not reached")
}
```

```text output=t11_weak
inside: true
gone buy milk
after: false
```

```text error=t11_weak
cute: t11_weak.cute:23: `holder.seen` is null
```

The line that stops the program is the `print` that uses `holder.seen!`. Its
exit code is 134, which is the code of an abort. The `deinit` line shows when
the item is deleted: the block is the scope of `item`, so the item goes at the
closing brace.

## Where to go next

`docs/GUIDE.md` covers each part of the language by topic, with samples for
values, collections, objects, background work, QML, SQL and testing.
`docs/SYNTAX.md` lists every rule.
