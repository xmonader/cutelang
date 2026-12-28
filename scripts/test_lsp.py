#!/usr/bin/env python3
"""Drives `cutec lsp` through a scripted editor session on examples/06-counter."""
import json
import pathlib
import shutil
import subprocess
import sys
import tempfile

ROOT = pathlib.Path(__file__).resolve().parent.parent
FILE = ROOT / "examples/06-counter/main.cute"
URI = FILE.as_uri()

server = subprocess.Popen(
    [ROOT / "target/release/cutec", "lsp", "--bindings", ROOT / "bindings/qt6"],
    stdin=subprocess.PIPE,
    stdout=subprocess.PIPE,
)


def send(method, params, id=None):
    message = {"jsonrpc": "2.0", "method": method, "params": params}
    if id is not None:
        message["id"] = id
    body = json.dumps(message).encode()
    server.stdin.write(b"Content-Length: %d\r\n\r\n" % len(body) + body)
    server.stdin.flush()


def receive():
    length = 0
    while (line := server.stdout.readline().strip()):
        name, value = line.split(b":")
        if name.lower() == b"content-length":
            length = int(value)
    return json.loads(server.stdout.read(length))


def expect(what, got, want):
    if got != want:
        server.kill()
        sys.exit(f"FAIL lsp {what}: expected {want!r}, got {got!r}")
    print(f"ok   lsp {what}")


def change(text, version):
    doc = {"uri": URI, "version": version}
    send("textDocument/didChange", {"textDocument": doc, "contentChanges": [{"text": text}]})
    return receive()["params"]["diagnostics"]


def definition_of(text, needle, offset, id, target=None):
    """Line and column the definition of the word at `needle` starts at."""
    at = text.index(needle) + offset
    line = text.count("\n", 0, at)
    character = at - (text.rfind("\n", 0, at) + 1)
    where = {"textDocument": {"uri": URI}, "position": {"line": line, "character": character}}
    send("textDocument/definition", where, id)
    result = receive()["result"]
    lines = (target or text).splitlines()
    return result and (result["uri"], lines[result["range"]["start"]["line"]].strip())


source = FILE.read_text()
send("initialize", {"capabilities": {}}, 1)
expect("initialize", receive()["result"]["capabilities"]["definitionProvider"], True)
send("initialized", {})
doc = {"uri": URI, "languageId": "cute", "version": 1, "text": source}
send("textDocument/didOpen", {"textDocument": doc})
expect("clean file", receive()["params"], {"uri": URI, "diagnostics": []})

broken = source.replace("enabled: count < limit", "enabled: count < limt")
found = change(broken, 2)
expect("one error", [d["message"] for d in found], ["undefined name `limt`"])
line = broken[: broken.index("limt")].count("\n")
expect("error line", found[0]["range"]["start"]["line"], line)
expect("syntax error", len(change(source + "\nfn (", 3)), 1)
expect("fixed again", change(source, 4), [])

expect("definition of a property", definition_of(source, "count < limit", 0, 2), (URI, "prop count: Int = 0"))
expect("definition of a function", definition_of(source, "report(win)", 2, 3), (URI, "fn report(w: CounterWindow) {"))
expect("definition of a child", definition_of(source, "win.resetButton", 6, 4), (URI, "QPushButton as resetButton {"))
expect("nothing at a comment", definition_of(source, "//", 1, 5), None)

change(source.replace("prop count: Int = 0", "prop  count:Int=0"), 5)
send("textDocument/formatting", {"textDocument": {"uri": URI}, "options": {}}, 6)
expect("formatting", receive()["result"][0]["newText"], source)
generic = source + "\nfn twice<Elem>(x: Elem) -> [Elem] {\n    let both: [Elem] = [x, x]\n    both\n}\n"
expect("generic function", change(generic, 7), [])
declared = (URI, "fn twice<Elem>(x: Elem) -> [Elem] {")
for what, needle, offset, id in [
    ("in a parameter", "x: Elem", 3, 20),
    ("in a result", "-> [Elem]", 4, 21),
    ("in a local", "both: [Elem]", 7, 22),
]:
    expect(f"definition of a type parameter {what}", definition_of(generic, needle, offset, id, generic), declared)
faces = source + """
interface Named {
    signal renamed(to: String)
    prop name: String
    fn greet() -> String
    fn twice() -> String { greet() + greet() }
}
object Person: QObject, Named {
    signal renamed(to: String)
    var name: String = "a"
    fn greet() -> String { name }
}
fn show(n: Named) {
    on n.renamed(to) { print(to) }
    print(n.greet() + n.twice() + n.name)
}
fn bounded<T: Named>(x: T) { print(x.greet()) }
"""
expect("interface", change(faces, 8), [])
for what, needle, offset, id, line in [
    ("a method through a value", "n.greet()", 2, 30, "fn greet() -> String"),
    ("a default method", "n.twice()", 2, 31, "fn twice() -> String { greet() + greet() }"),
    ("a property", "n.name)", 2, 32, "prop name: String"),
    ("a signal", "n.renamed", 2, 33, "signal renamed(to: String)"),
    ("a method through a constraint", "x.greet()", 2, 34, "fn greet() -> String"),
    ("a requirement in a default", "greet() + greet()", 0, 35, "fn greet() -> String"),
    ("an interface in a base list", "QObject, Named", 9, 37, "interface Named {"),
    ("an interface as a constraint", "T: Named", 3, 38, "interface Named {"),
]:
    expect(f"definition of {what}", definition_of(faces, needle, offset, id, faces), (URI, line))
# A Qt thread needs the mark, which the formatter knows.
threaded = source + "\nfn spin() { QThread().quit() }\n"
found = change(threaded, 9)
message = "nothing checks what a Qt thread touches: use `background`, or mark `spin` with `@unchecked`"
expect("a Qt thread", [d["message"] for d in found], [message])
marked = threaded.replace("fn spin", "@unchecked fn spin")
expect("a marked Qt thread", change(marked, 10), [])
change(marked.replace("@unchecked fn spin() {", "@unchecked   fn spin(){"), 11)
send("textDocument/formatting", {"textDocument": {"uri": URI}, "options": {}}, 50)
expect("formatting of a mark", receive()["result"][0]["newText"], marked)
change(source, 12)
# A test file, listed in `cute_add_test`, is checked with the app's sources.
APP = ROOT / "examples/07-todo/main.cute"
TEST = ROOT / "examples/07-todo/test/todo_test.cute"
test_source = TEST.read_text()
URI = TEST.as_uri()
doc = {"uri": URI, "languageId": "cute", "version": 1, "text": test_source}
send("textDocument/didOpen", {"textDocument": doc})
expect("clean test file", receive()["params"], {"uri": URI, "diagnostics": []})
expect(
    "definition from a test lands in the app",
    definition_of(test_source, "w.addButton", 2, 9, APP.read_text()),
    (APP.as_uri(), "QPushButton as addButton {"),
)
expect(
    "definition of a test helper",
    definition_of(test_source, "filled(3)", 0, 10),
    (URI, "test fn filled(n: Int) -> owned TodoWindow {"),
)
found = change(test_source.replace("w.list.count == 1", "w.list.count == true"), 2)
expect("error in a test file", [d["message"] for d in found], ["cannot compare `Int` with `Bool`"])
send("textDocument/didClose", {"textDocument": {"uri": URI}})

# Two modules, found through the `cute_modules.txt` that CMake writes.
project = pathlib.Path(tempfile.mkdtemp()).resolve()
(project / "lib").mkdir()
(project / "build").mkdir()
ITEM = project / "lib/item.cute"
item_source = "struct Item {\n    name: String\n}\n\nfn label(i: Item) -> String { i.name }\n"
ITEM.write_text(item_source)
MAIN = project / "main.cute"
main_source = "import Models\n\nfn main() {\n    print(label(Item(\"a\")))\n}\n"
MAIN.write_text(main_source)
(project / "build/models.manifest").write_text(f"module Models\nsource {ITEM}\n")
(project / "build/app.manifest").write_text(f"source {MAIN}\nuses {project}/build/models.manifest\n")
(project / "build/cute_modules.txt").write_text(f"{project}/build/models.manifest\n{project}/build/app.manifest\n")
URI = MAIN.as_uri()
doc = {"uri": URI, "languageId": "cute", "version": 1, "text": main_source}
send("textDocument/didOpen", {"textDocument": doc})
expect("a file that imports a module", receive()["params"], {"uri": URI, "diagnostics": []})
expect(
    "definition in another module",
    definition_of(main_source, "label(", 0, 40, item_source),
    (ITEM.as_uri(), "fn label(i: Item) -> String { i.name }"),
)
URI = ITEM.as_uri()
doc = {"uri": URI, "languageId": "cute", "version": 1, "text": item_source}
send("textDocument/didOpen", {"textDocument": doc})
expect("a file of a library", receive()["params"], {"uri": URI, "diagnostics": []})
found = change(item_source.replace("{ i.name }", "{ i.nme }"), 2)
expect("error in a library", [d["message"] for d in found], ["`Item` has no member `nme`; did you mean `name`?"])
# The importer is checked with the text that is open, not the one on disk.
URI = MAIN.as_uri()
published = []
send("textDocument/didChange", {"textDocument": {"uri": URI, "version": 2}, "contentChanges": [{"text": main_source}]})
for _ in range(2):
    params = receive()["params"]
    published.append((params["uri"], len(params["diagnostics"])))
expect("the library's error from its importer", sorted(published), sorted([(MAIN.as_uri(), 0), (ITEM.as_uri(), 1)]))
shutil.rmtree(project)

send("no/such/method", {}, 7)
expect("unknown method", receive()["error"]["code"], -32601)
send("shutdown", None, 8)
receive()
send("exit", None)
expect("exit code", server.wait(timeout=10), 0)
