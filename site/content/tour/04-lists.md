---
title: Lists and maps
summary: "[T] is a QList, [K: V] is a QHash."
---

`[String]` is a list of strings and `[String: Int]` maps strings to numbers.
They are Qt's `QList` and `QHash`, so their methods are the Qt ones. `0..n` is a
range that stops before `n`. Reading a missing key with `ages["x"]` gives
`null`.

```cute
fn main() {
    var tasks = ["buy milk", "write report"]
    tasks.append("call Sam")

    for i in 0..tasks.size() {
        print("{i + 1}. {tasks[i]}")
    }
    print(tasks.filter(|t| t.startsWith("c")).join(", "))

    var ages: [String: Int] = ["Ada": 36]
    ages["Grace"] = 85
    print("Grace is {ages["Grace"] ?? 0}")
    print("Linus is {ages.value("Linus", -1)}")
}
```

```output
1. buy milk
2. write report
3. call Sam
call Sam
Grace is 85
Linus is -1
```

## Exercise

Sort `["pear", "apple", "fig"]` and print the result separated by commas.

```cute
fn main() {
    let fruit = ["pear", "apple", "fig"]
    print(fruit.sorted().join(", "))
}
```

```output
apple, fig, pear
```
