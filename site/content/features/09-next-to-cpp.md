---
title: The same program in C++
summary: The counter from the front page, written in Cute and in C++ with Qt Widgets.
---

Both programs open the same window: a label that shows a count, and a button
that adds one and switches itself off at three. Both make `count` a Qt property
with a change signal.

## In Cute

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

## In C++

```cpp
#include <QApplication>
#include <QLabel>
#include <QPushButton>
#include <QVBoxLayout>

class Counter : public QWidget {
    Q_OBJECT
    Q_PROPERTY(int count READ count WRITE setCount NOTIFY countChanged)

public:
    Counter() {
        auto *layout = new QVBoxLayout(this);
        auto *label = new QLabel;
        auto *button = new QPushButton("Increment");
        layout->addWidget(label);
        layout->addWidget(button);

        auto refresh = [this, label, button] {
            label->setText(QString("Count: %1").arg(m_count));
            button->setEnabled(m_count < 3);
        };
        connect(this, &Counter::countChanged, this, refresh);
        connect(button, &QPushButton::clicked, this,
                [this] { setCount(m_count + 1); });
        refresh();
    }

    int count() const { return m_count; }

    void setCount(int count) {
        if (m_count == count)
            return;
        m_count = count;
        emit countChanged();
    }

signals:
    void countChanged();

private:
    int m_count = 0;
};

int main(int argc, char **argv) {
    QApplication app(argc, argv);
    Counter window;
    window.show();
    return app.exec();
}

#include "main.moc"
```

## Where the difference comes from

Without blank lines, the Cute program has 20 lines and the C++ program 42.

- `prop count: Int = 0` stands for the `Q_PROPERTY` line, the getter, the setter
  that compares before it emits, the signal and the member.
- In the `tree`, a widget is put into the layout around it, so there are no
  `addWidget` calls.
- `text: "Count: {count}"` is updated when `count` changes. In C++ the function
  `refresh` does that. It has to be connected, and called once at the start.

A C++ program that does not need `count` to be a property can be shorter: it can
change the label in the click handler. The C++ version here was compiled with
GCC 15 and Qt 6.10.2.
