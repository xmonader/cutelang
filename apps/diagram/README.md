# Diagram

A diagram editor written in Cute, on Qt Widgets (`QGraphicsScene` and
`QGraphicsView`).

## What it does

It draws rectangles, rounded rectangles, ellipses, diamonds, text and notes,
joined by connectors that stay attached when a shape moves. A connector is
straight, goes in right angles, or goes in right angles around the shapes in
its way, with an arrow head at either end and an optional label.

| To | Do |
|---|---|
| add a shape | pick a tool (R, U, E, D, T, N), then click or drag on the page; drag its tool bar button onto the page; or Insert (Ctrl+1 to Ctrl+6) |
| connect | the Connect tool (C), drag from shape to shape; or select shapes and press Ctrl+K |
| select | click; Ctrl or Shift click adds; drag on empty space for a rubber band; Ctrl+A |
| move | drag, or the arrow keys (Shift: a grid step). Alt while dragging turns snapping off |
| resize | drag one of the eight handles of the one selected shape; the side or corner opposite stays where it is |
| rotate | drag the round handle above the selection (Shift: steps of 15 degrees); Ctrl+Shift+L and Ctrl+Shift+R turn a quarter left or right; or type the angle in the Style panel |
| type text | double click or F2; Return keeps, Shift+Return starts a line, Escape drops |
| group | Ctrl+G, Ctrl+Shift+G |
| change the order | Ctrl+] and Ctrl+[, with Shift for the very front or back |
| align, distribute | the Arrange menu |
| copy, paste, duplicate | Ctrl+C, Ctrl+X, Ctrl+V, Ctrl+D; also between windows |
| undo, redo | Ctrl+Z, Ctrl+Y; one drag is one step |
| zoom | Ctrl+wheel about the pointer, Ctrl+=, Ctrl+-, Ctrl+0, Ctrl+9 (fit) |
| pan | the wheel, the middle button, or Space and drag |

A turned shape carries its text with it. Several selected shapes turn about the
middle of the box around them, and one drag or command is one step of undo.
Connectors end on the turned outline; hit tests, the rubber band, aligning,
distributing, snapping, fit to window and the exports all use the shape as it
is turned. When a turned shape is resized the grid applies to its width and
height, since its sides cannot lie on grid lines.

The Style panel sets fill, line, width, dashes, text colour and size, bold,
italic, the route and the arrows. File exports SVG, PNG and PDF and sets the
page size.

Files are JSON with a format name and a version number. They are written in one
step, so a failed save leaves the old file. A damaged file, or one with numbers
out of range, repeated ids, connectors to nothing or groups in a circle, is
refused with the file name and the reason. The same checks apply to what is
pasted. Unsaved work is copied every few seconds to the program's data folder
and offered again if the program did not end normally. Saving over a file that
another window or program has changed asks first.

## What it does not do

- Connectors leave a shape where the line to the other shape crosses it (or at
  the middle of a side for right angles). There are no chosen ports and no bend
  points, so lines can cross or overlap.
- A connector set to "Around shapes" keeps 12 units from shapes, not from other
  connectors. It takes the plain right angle route when there is no way, or
  when more than 60 shapes are within 300 units of its ends; a shape that one
  end lies inside counts as background. Every such connector is routed again
  when any shape changes: one with 60 shapes to avoid takes about 13 ms in a
  Release build, so hundreds of them make dragging slow.
- Only one shape at a time is resized. Connector labels stay level.
- Images cannot be placed, and SVG or other formats cannot be imported.
- A PDF holds labels as text, SVG as text elements. A copied label comes out
  line by line, as it is wrapped on the page, and the label of a turned shape
  can come out in pieces.
- A picture larger than 8192 pixels on a side is scaled down.
- A diagram whose file would pass 32 MB is not saved; the message says so.
- A label holds 10,000 characters and shows at most 200 lines.

## The file and older versions

A diagram with a turned shape is written as version 2 of the format, with an
`angle` on those shapes (degrees clockwise), and so is one with a connector set
to go around shapes (`"route": "around"`). Every other diagram is still version
1, the same as before. A version of the program from before rotation
refuses a version 2 file with "it was written by a newer version of this
program", so it cannot show the shapes unturned and save the angles away. An
angle that is not a number from -360 to 360 makes the file refused, like any
other bad value.

## Build, run, test

    make            # builds into build/apps/diagram
    make run ARGS="plan.diagram"
    make test
    make clean

Or with CMake alone:

    cmake -S . -B build -G Ninja -DCMAKE_PREFIX_PATH=<repository>/cmake
    cmake --build build --target check

`--quit-after SECONDS` closes the program by itself, for trying it unattended.

## Layout

| Folder | Holds |
|---|---|
| `src/domain` | the document, edits and undo, geometry, snapping, the file format, SVG, and `Editor`, which has every change a person can make. No widgets |
| `src/store` | files, recovery copies, recent files |
| `src/ui` | the scene that mirrors the document, the canvas (mouse and keys), the label box, the style panel, the window |
| `test` | `domain_test`, `storage_test`, `window_test` and `rotate_test` (real mouse and key events on the view), `large_test`, and `rig.cute` that the window tests share |

The document is the only state. An edit records what each changed element was
and what it became, so undo is the same code for every kind of change, and a
drag is one edit because the changes made during it are gathered until the
button is released. `Editor` tells the scene which elements changed.

## Graphics items

Each element is one item: `ShapeItem` or `ConnectorItem` in `ui/mirror.cute`,
both derived from `QGraphicsItem`. A change to an element reaches its item, which
moves or draws itself again. `removeItem` with the result ignored deletes it.
The view turns mouse tracking on, because the cursor over a resize grip and a
drag whose release went elsewhere both need moves with no button held.

## Size of 10,000 elements

`build/apps/diagram/diagram.large_test` prints these for 5,000 shapes with text
and 5,000 connectors in a Release build (offscreen platform, window of 1200 by
800, a shared 22 core machine; with other work running, the drag and SVG times have been up to twice these):

| Step | Time |
|---|---|
| open the file (5.5 MB) | 0.7 to 0.9 s |
| first paint | 0.25 s |
| select all | 100 to 120 ms |
| drag all, each step | 50 to 70 ms |
| undo or redo of that drag | 50 to 60 ms |
| zoom | 10 to 100 ms |
| save | 200 to 240 ms |
| export SVG | 0.8 to 0.9 s |
| delete all, and undo it | 0.1 s, 0.3 to 0.4 s |

The process holds 44 MB before opening, 196 MB with the diagram shown and about
236 MB at most.
