---
title: Example windows
summary: Small windows from the examples folder.
---

## Counter

A label bound to a count, and a button that disables itself at the limit.

![A counter window showing Count: 2 with Increment and Reset buttons](../img/example-counter.png)

[examples/06-counter](https://github.com/xmonader/cutelang/tree/master/examples/06-counter)

## To-do

Nested layouts, a button enabled only when the input has text, and a list that
gives items back to the caller.

![A to-do window with two entries and a third task typed in the input](../img/example-todo.png)

[examples/07-todo](https://github.com/xmonader/cutelang/tree/master/examples/07-todo)

## A layout written in Cute

`FlowLayout` overrides Qt's virtual functions and owns its items. The buttons
wrap to a new line when the next one does not fit.

![Eight buttons wrapped onto several rows by a flow layout](../img/example-flow.png)

[examples/14-flow-layout](https://github.com/xmonader/cutelang/tree/master/examples/14-flow-layout)
