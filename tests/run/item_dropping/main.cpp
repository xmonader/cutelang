// A call that deletes some of what a table, model or item holds looks at what
// it can delete, not at everything: filling a table stays linear. What it does
// delete is noticed.
#include <cute/runtime.h>

#include <QtGui/QStandardItemModel>
#include <QtWidgets/QApplication>
#include <QtWidgets/QFormLayout>
#include <QtWidgets/QLineEdit>
#include <QtWidgets/QTableWidget>
#include <QtWidgets/QVBoxLayout>
#include <QtWidgets/QTreeWidget>

#include <cstdio>

static int failures = 0;
#define CHECK(x) \
    do { \
        if (!(x)) { \
            std::printf("FAIL line %d: %s\n", __LINE__, #x); \
            ++failures; \
        } \
    } while (false)

// The calls as `cutec` emits them.
#define DROPPING(owner, name, ...) \
    cute::dropping<cute::drops::name>( \
        owner, [](auto *o, auto &&...a) -> decltype(auto) { return o->name(std::forward<decltype(a)>(a)...); }, \
        __VA_ARGS__)

template <class Item> static cute::Weak<Item> seen(QObject *owner, Item *item) {
    cute::Registry::instance().lend(item, owner, true);
    return item;
}

static std::uint64_t looked_since(std::uint64_t &then) {
    const std::uint64_t now = cute::dropping_looked();
    const std::uint64_t out = now - then;
    then = now;
    return out;
}

static void table() {
    const int n = 200;
    QTableWidget table(n, 4);
    // With no item recorded at all nothing would be looked at.
    QTableWidgetItem recorded;
    const auto any = seen(&table, &recorded);
    std::uint64_t then = cute::dropping_looked();
    for (int row = 0; row < n; ++row) DROPPING(&table, setItem, row, 0, new QTableWidgetItem("a"));
    for (int i = 0; i < 4; ++i) DROPPING(&table, setHorizontalHeaderItem, i, new QTableWidgetItem("h"));
    for (int row = 0; row < n; ++row) DROPPING(&table, setVerticalHeaderItem, row, new QTableWidgetItem("v"));
    CHECK(looked_since(then) == 0);

    auto old = seen(&table, table.item(0, 0));
    const auto kept = seen(&table, table.item(1, 0));
    DROPPING(&table, setItem, 0, 0, new QTableWidgetItem("b"));
    CHECK(old.data() == nullptr && kept.data() != nullptr);
    CHECK(looked_since(then) == 1);
    // The same item again, and a cell that is not there, delete nothing.
    DROPPING(&table, setItem, 1, 0, table.item(1, 0));
    CHECK(kept.data() != nullptr);
    auto head = seen(&table, table.horizontalHeaderItem(1));
    DROPPING(&table, setHorizontalHeaderItem, 1, new QTableWidgetItem("h"));
    CHECK(head.data() == nullptr);
    head = seen(&table, table.verticalHeaderItem(1));
    DROPPING(&table, setVerticalHeaderItem, 1, new QTableWidgetItem("v"));
    CHECK(head.data() == nullptr);
    looked_since(then);
    old = seen(&table, table.item(2, 0));
    head = seen(&table, table.verticalHeaderItem(2));
    DROPPING(&table, removeRow, 2);
    CHECK(old.data() == nullptr && head.data() == nullptr && kept.data() != nullptr);
    CHECK(looked_since(then) <= 5);
    DROPPING(&table, removeRow, 100000);
    CHECK(looked_since(then) == 0);
    table.setItem(3, 3, new QTableWidgetItem("c"));
    old = seen(&table, table.item(3, 3));
    head = seen(&table, table.horizontalHeaderItem(3));
    DROPPING(&table, removeColumn, 3);
    CHECK(old.data() == nullptr && head.data() == nullptr);
    looked_since(then);
    old = seen(&table, table.item(table.rowCount() - 1, 0));
    DROPPING(&table, setRowCount, table.rowCount() - 1);
    CHECK(old.data() == nullptr && kept.data() != nullptr);
    CHECK(looked_since(then) <= 4);
    table.setItem(0, 2, new QTableWidgetItem("d"));
    old = seen(&table, table.item(0, 2));
    DROPPING(&table, setColumnCount, 2);
    CHECK(old.data() == nullptr && kept.data() != nullptr);
    old = seen(&table, table.item(0, 0));
    head = seen(&table, table.verticalHeaderItem(0));
    cute::dropping<cute::drops::clearContents>(&table, [](auto *o) { o->clearContents(); });
    CHECK(old.data() == nullptr && head.data() != nullptr);
}

static void model() {
    const int n = 200;
    QStandardItemModel model(n, 3);
    QStandardItem recorded;
    const auto any = seen(&model, &recorded);
    std::uint64_t then = cute::dropping_looked();
    for (int row = 0; row < n; ++row) DROPPING(&model, setItem, row, 0, new QStandardItem("a"));
    for (int row = 0; row < n; ++row) DROPPING(&model, setItem, row, new QStandardItem("b"));
    CHECK(looked_since(then) == n);  // each replaced the one before it
    for (int row = 0; row < n; ++row) DROPPING(&model, setVerticalHeaderItem, row, new QStandardItem("v"));
    DROPPING(&model, setHorizontalHeaderItem, 0, new QStandardItem("h"));
    CHECK(looked_since(then) == 0);

    QStandardItem *top = model.item(0);
    DROPPING(top, setChild, 0, 0, new QStandardItem("c"));
    DROPPING(top, setChild, 1, new QStandardItem("d"));
    top->child(0)->appendRow(new QStandardItem("under"));
    auto child = seen(&model, top->child(0));
    auto under = seen(&model, top->child(0)->child(0));
    const auto other = seen(&model, top->child(1));
    looked_since(then);
    DROPPING(top, setChild, 0, new QStandardItem("e"));
    CHECK(child.data() == nullptr && under.data() == nullptr && other.data() != nullptr);
    CHECK(looked_since(then) == 2);
    child = seen(&model, top->child(1));
    DROPPING(top, removeRow, 1);
    CHECK(child.data() == nullptr);
    child = seen(&model, top->child(0));
    DROPPING(top, setRowCount, 0);
    CHECK(child.data() == nullptr);

    auto row = seen(&model, model.item(1));
    auto head = seen(&model, model.verticalHeaderItem(1));
    const auto stays = seen(&model, model.item(3));
    looked_since(then);
    DROPPING(&model, removeRow, 1);
    CHECK(row.data() == nullptr && head.data() == nullptr && stays.data() != nullptr);
    CHECK(looked_since(then) <= 4);
    row = seen(&model, model.item(1));
    DROPPING(static_cast<QAbstractItemModel *>(&model), removeRows, 1, 1);
    CHECK(row.data() == nullptr && stays.data() != nullptr);
    top->appendRow(new QStandardItem("f"));
    child = seen(&model, top->child(0));
    DROPPING(&model, removeRows, 0, 1, model.indexFromItem(top));
    CHECK(child.data() == nullptr && stays.data() != nullptr);
    head = seen(&model, model.horizontalHeaderItem(0));
    row = seen(&model, model.item(0));
    DROPPING(&model, removeColumn, 0);
    CHECK(head.data() == nullptr && row.data() == nullptr && stays.data() == nullptr);
    model.setColumnCount(1);
    model.setItem(0, 0, new QStandardItem("g"));
    row = seen(&model, model.item(0));
    DROPPING(&model, setColumnCount, 0);
    CHECK(row.data() == nullptr);
}

static void tree() {
    QTreeWidget tree;
    const auto head = seen(&tree, tree.headerItem());
    DROPPING(&tree, setHeaderItem, new QTreeWidgetItem);
    CHECK(head.data() == nullptr);
}

/// A layout is asked only for the items that go.
static void layouts() {
    const int n = 200;
    QWidget host;
    auto *box = new QVBoxLayout(&host);
    QList<QWidget *> widgets;
    for (int i = 0; i < n; ++i) {
        widgets.append(new QWidget);
        box->addWidget(widgets.last());
    }
    QTableWidgetItem recorded;
    const auto any = seen(&host, &recorded);
    auto item = seen(box, box->itemAt(0));
    const auto stays = seen(box, box->itemAt(1));
    std::uint64_t then = cute::dropping_looked();
    DROPPING(box, removeWidget, widgets[0]);
    CHECK(item.data() == nullptr && stays.data() != nullptr);
    CHECK(looked_since(then) == 1);

    QWidget other;
    auto *form = new QFormLayout(&other);
    for (int i = 0; i < n; ++i) form->addRow("a", new QLineEdit);
    const auto label = seen(form, form->itemAt(0, QFormLayout::LabelRole));
    const auto kept = seen(form, form->itemAt(1, QFormLayout::LabelRole));
    then = cute::dropping_looked();
    DROPPING(form, removeRow, 0);
    CHECK(label.data() == nullptr && kept.data() != nullptr);
    CHECK(looked_since(then) == 2);
    auto *field = form->itemAt(5, QFormLayout::FieldRole)->widget();
    const auto gone = seen(form, form->itemAt(5, QFormLayout::FieldRole));
    DROPPING(form, removeRow, field);
    CHECK(gone.data() == nullptr && kept.data() != nullptr);
    CHECK(looked_since(then) == 2);
}

int main(int argc, char **argv) {
    qputenv("QT_QPA_PLATFORM", "offscreen");
    QApplication app(argc, argv);
    table();
    model();
    tree();
    layouts();
    std::printf(failures == 0 ? "ok\n" : "%d failures\n", failures);
    return failures == 0 ? 0 : 1;
}
