// The runtime of item classes, driven by classes written as `cutec` emits them.
// A scene, list, tree, table, model, layout, undo stack and document delete them
// in every order, and what the design takes Qt to do is asserted.
#include <cute/runtime.h>

#include <QtGui/QStandardItemModel>
#include <QtGui/QTextBlock>
#include <QtGui/QTextCursor>
#include <QtGui/QTextDocument>
#include <QtGui/QUndoStack>
#include <QtWidgets/QApplication>
#include <QtWidgets/QGraphicsItemGroup>
#include <QtWidgets/QGraphicsScene>
#include <QtWidgets/QListWidget>
#include <QtWidgets/QTableWidget>
#include <QtWidgets/QTreeWidget>
#include <QtWidgets/QVBoxLayout>

#include <cstdio>

static int failures = 0;
#define CHECK(x) \
    do { \
        if (!(x)) { \
            std::printf("FAIL line %d: %s\n", __LINE__, #x); \
            ++failures; \
        } \
    } while (false)

static int gone = 0;

// ----- classes as `cutec` emits them -----

class Dot : private cute::Enroll<Dot>, public QGraphicsItem {
    cute::Retire<Dot> cute_retire_{this};

public:
    explicit Dot(QGraphicsItem *parent = nullptr)
        : cute::Enroll<Dot>(static_cast<void *>(this), sizeof(Dot)), QGraphicsItem(parent) {}
    ~Dot() override {
        cute::leaving(this);
        ++gone;
    }
    QRectF boundingRect() const override { return {0, 0, 4, 4}; }
    void paint(QPainter *, const QStyleOptionGraphicsItem *, QWidget *) override {}
    bool sceneEvent(QEvent *event) override;
    std::function<void(Dot *)> on_event;
    cute::Selves cute_selves;
};
bool Dot::sceneEvent(QEvent *) {
    const cute::InItem cute_in(this);
    if (on_event) on_event(this);
    return true;
}

// A class derived from an item class enrolls again, with its own size.
class Big : private cute::Enroll<Big>, public Dot {
public:
    Big() : cute::Enroll<Big>(static_cast<void *>(this), sizeof(Big)) {}
    ~Big() override {
        cute::leaving(this);
        ++gone;
    }
    double padding[32]{};
};

#define ITEM_CLASS(Name, Base) \
    class Name : private cute::Enroll<Name>, public Base { \
        cute::Retire<Name> cute_retire_{this}; \
\
    public: \
        template <class... A> \
        explicit Name(A &&...a) : cute::Enroll<Name>(static_cast<void *>(this), sizeof(Name)), Base(std::forward<A>(a)...) {} \
        ~Name() override { \
            cute::leaving(this); \
            ++gone; \
        } \
    };
ITEM_CLASS(Row, QListWidgetItem)
ITEM_CLASS(Node, QTreeWidgetItem)
ITEM_CLASS(Cell, QTableWidgetItem)
ITEM_CLASS(Entry, QStandardItem)
ITEM_CLASS(Data, QTextBlockUserData)
ITEM_CLASS(Gap, QSpacerItem)

class Command : private cute::Enroll<Command>, public QUndoCommand {
    cute::Retire<Command> cute_retire_{this};

public:
    bool obsolete = false;
    int merge_id = -1;
    explicit Command(QUndoCommand *parent = nullptr)
        : cute::Enroll<Command>(static_cast<void *>(this), sizeof(Command)),
          QUndoCommand(cute::held_by(static_cast<void *>(this), parent)) {}
    ~Command() override {
        cute::leaving(this);
        ++gone;
    }
    void redo() override {
        const cute::InItem cute_in(this);
        if (obsolete) setObsolete(true);
    }
    int id() const override { return merge_id; }
    bool mergeWith(const QUndoCommand *) override { return true; }
};

// ----- scene -----

static void scene_orders() {
    // The scene goes first: the owner then does nothing.
    gone = 0;
    cute::Weak<Dot> seen;
    {
        cute::Owned<Dot> dot(new Dot);
        {
            cute::Owned<QGraphicsScene> scene(new QGraphicsScene);
            scene->addItem(cute::taken<QGraphicsItem>(dot.get()));
            seen = dot.get();
        }
        CHECK(gone == 1 && !dot && seen.data() == nullptr);
    }
    CHECK(gone == 1);
    // The owner goes first: the scene still has it.
    gone = 0;
    {
        QGraphicsScene scene;
        {
            cute::Owned<Dot> dot(new Dot);
            scene.addItem(cute::taken<QGraphicsItem>(dot.get()));
            seen = dot.get();
        }
        CHECK(gone == 0 && seen.data() != nullptr);
    }
    CHECK(gone == 1 && seen.data() == nullptr);
    // The reference goes first.
    gone = 0;
    {
        cute::Owned<Dot> dot(new Dot);
        { const cute::Checked<Dot> reference = dot.checked(); }
    }
    CHECK(gone == 1);
}

static void scene_removal() {
    gone = 0;
    QGraphicsScene scene;
    cute::Owned<Dot> dot(new Dot);
    scene.addItem(cute::taken<QGraphicsItem>(dot.get()));
    const cute::Weak<Dot> seen = dot.get();
    static_cast<void>(cute::remove_item(&scene, static_cast<QGraphicsItem *>(dot.get())));
    CHECK(gone == 1 && seen.data() == nullptr && !dot);

    // Kept: the result owns it, and no older owner deletes it.
    gone = 0;
    cute::Owned<QGraphicsItem> back;
    {
        cute::Owned<Dot> first(new Dot);
        scene.addItem(cute::taken<QGraphicsItem>(first.get()));
        back = cute::remove_item(&scene, static_cast<QGraphicsItem *>(first.get()));
    }
    CHECK(gone == 0 && back);
    back = nullptr;
    CHECK(gone == 1);

    // Children and a derived class, deleted with the parent. A reference to the
    // end of the larger object finds the same record.
    gone = 0;
    cute::Weak<Dot> big;
    {
        cute::Owned<Dot> parent(new Dot);
        auto *child = new Big;
        big = child;
        child->setParentItem(parent.get());
        CHECK(cute::Registry::instance().find(&child->padding[31]) == cute::Registry::instance().find(child));
    }
    CHECK(gone == 3 && big.data() == nullptr);  // Dot, Big twice

    // A Qt child of a program item reads as deleted with it.
    cute::Weak<QGraphicsRectItem> rect;
    {
        cute::Owned<Dot> parent(new Dot);
        auto *child = new QGraphicsRectItem(parent.get());
        cute::Registry::instance().lend(child, &scene, true);
        rect = child;
    }
    CHECK(rect.data() == nullptr);
}

static void removal_in_own_handler() {
    gone = 0;
    QGraphicsScene scene;
    auto *item = new Dot;
    scene.addItem(item);
    const cute::Weak<Dot> seen = item;
    item->on_event = [&](Dot *self) {
        static_cast<void>(cute::remove_item(&scene, static_cast<QGraphicsItem *>(self)));
        CHECK(gone == 0);
    };
    QEvent event(QEvent::User);
    scene.sendEvent(item, &event);
    CHECK(gone == 0 && seen.data() != nullptr && item->scene() == nullptr);
    QCoreApplication::processEvents();
    CHECK(gone == 1 && seen.data() == nullptr);

    // Put back before the event loop runs: it stays.
    gone = 0;
    item = new Dot;
    scene.addItem(item);
    item->on_event = [&](Dot *self) {
        static_cast<void>(cute::remove_item(&scene, static_cast<QGraphicsItem *>(self)));
    };
    scene.sendEvent(item, &event);
    scene.addItem(cute::taken<QGraphicsItem>(item));
    QCoreApplication::processEvents();
    CHECK(gone == 0 && item->scene() == &scene);
    scene.clear();
    CHECK(gone == 1);

    // The child removes its parent from the child's own handler.
    gone = 0;
    auto *parent = new Dot;
    auto *child = new Dot(parent);
    scene.addItem(parent);
    child->on_event = [&](Dot *self) {
        static_cast<void>(cute::remove_item(&scene, self->parentItem()));
        CHECK(gone == 0);
    };
    scene.sendEvent(child, &event);
    CHECK(gone == 0);
    QCoreApplication::processEvents();
    CHECK(gone == 2);
}

// ----- the other families, and what Qt does for them -----

static void lists_trees_tables() {
    gone = 0;
    {
        QListWidget list;
        cute::Owned<Row> row(new Row(QStringLiteral("a")));
        list.addItem(cute::taken<QListWidgetItem>(row.get()));
        CHECK(row->listWidget() == &list);
        const cute::Weak<Row> seen = row.get();
        {
            const cute::Owned<QListWidgetItem> taken(list.takeItem(0));
            CHECK(taken->listWidget() == nullptr);  // (probe)
        }
        CHECK(gone == 1 && seen.data() == nullptr);
        auto *made = new Row(&list);
        const cute::Weak<Row> second = made;
        list.clear();
        CHECK(gone == 2 && second.data() == nullptr);
    }
    gone = 0;
    {
        QTreeWidget tree;
        auto *top = new Node(&tree);
        auto *under = new Node(top);
        const cute::Weak<Node> seen = under;
        CHECK(under->treeWidget() == &tree);
        {
            const cute::Owned<QTreeWidgetItem> taken(tree.takeTopLevelItem(0));
            CHECK(taken->treeWidget() == nullptr && taken->parent() == nullptr);  // (probe)
        }
        CHECK(gone == 2 && seen.data() == nullptr);
        auto *again = new Node(&tree);
        auto *child = new Node(again);
        {
            const auto back = cute::remove_child(static_cast<QTreeWidgetItem *>(again), static_cast<QTreeWidgetItem *>(child));
            CHECK(back && child->parent() == nullptr);
        }
        CHECK(gone == 3);
    }
    CHECK(gone == 4);
    gone = 0;
    {
        QTableWidget table(1, 1);
        auto *cell = new Cell;
        table.setItem(0, 0, cell);
        CHECK(cell->tableWidget() == &table);
        {
            const cute::Owned<QTableWidgetItem> taken(table.takeItem(0, 0));
            CHECK(taken->tableWidget() == nullptr);  // (probe)
        }
        CHECK(gone == 1);
        const cute::Weak<Cell> seen = new Cell;
        table.setItem(0, 0, seen.data());
        table.setItem(0, 0, new Cell);
        CHECK(gone == 2 && seen.data() == nullptr);
    }
    CHECK(gone == 3);
    gone = 0;
    {
        cute::Owned<Entry> entry(new Entry);
        {
            QStandardItemModel model;
            model.appendRow(cute::taken<QStandardItem>(entry.get()));
            CHECK(entry->model() == &model && entry->parent() == nullptr);
            const cute::Owned<QStandardItem> taken(model.takeItem(0));
            CHECK(taken->model() == nullptr);  // (probe)
        }
        CHECK(gone == 1 && !entry);
        cute::Owned<Entry> parent(new Entry);
        auto *child = new Entry;
        const cute::Weak<Entry> seen = child;
        parent->appendRow(child);
        CHECK(child->parent() == parent.get());
        parent = nullptr;
        CHECK(gone == 3 && seen.data() == nullptr);
    }
}

static void layouts_and_documents() {
    gone = 0;
    {
        QWidget widget;
        auto *layout = new QVBoxLayout(&widget);
        auto *gap = new Gap(3, 4);
        layout->addItem(gap);
        static_cast<void>(cute::remove_layout_item(static_cast<QLayout *>(layout), static_cast<QLayoutItem *>(gap)));
        CHECK(gone == 1 && layout->count() == 0);
        // A nested layout loses its Qt parent on the way out. (probe)
        auto *inner = new QHBoxLayout;
        layout->addLayout(inner);
        CHECK(inner->parent() == layout);
        const auto back = cute::remove_layout_item(static_cast<QLayout *>(layout), static_cast<QLayoutItem *>(inner));
        CHECK(back && inner->parent() == nullptr);
    }
    gone = 0;
    {
        QTextDocument document;
        document.setPlainText(QStringLiteral("a"));
        auto *data = new Data;
        const cute::Weak<Data> seen = data;
        document.firstBlock().setUserData(data);
        document.firstBlock().setUserData(new Data);
        CHECK(gone == 1 && seen.data() == nullptr);
    }
    CHECK(gone == 2);
}

static void undo_stack() {
    gone = 0;
    {
        QUndoStack stack;
        auto *obsolete = new Command;
        obsolete->obsolete = true;
        cute::Weak<Command> seen = obsolete;
        stack.push(obsolete);
        CHECK(gone == 1 && seen.data() == nullptr);  // (probe) deleted inside push
        auto *first = new Command;
        first->merge_id = 1;
        stack.push(first);
        auto *second = new Command;
        second->merge_id = 1;
        seen = second;
        stack.push(second);
        CHECK(gone == 2 && seen.data() == nullptr);  // (probe) merged away inside push
        stack.undo();
        seen = first;
        stack.push(new Command);
        CHECK(gone == 3 && seen.data() == nullptr);  // (probe) push drops what was undone
        stack.clear();
        CHECK(gone == 4);
        // A command with a parent belongs to it.
        auto *macro = new Command;
        cute::Weak<Command> child;
        {
            const cute::Owned<Command> made(new Command(macro));
            child = made.get();
        }
        CHECK(gone == 4 && child.data() != nullptr);
        stack.push(macro);
    }
    CHECK(gone == 6);
}

static void between_scenes() {
    QGraphicsScene a;
    QGraphicsScene b;
    auto *parent = new Dot;
    auto *child = new Dot;
    a.addItem(parent);
    b.addItem(child);
    // Qt crashes on this unless the item leaves its scene first. (probe)
    static_cast<void>(cute::set_parent_item(static_cast<QGraphicsItem *>(child), parent));
    CHECK(child->scene() == &a && child->parentItem() == parent);
    auto *group = new QGraphicsItemGroup;
    b.addItem(group);
    cute::add_to_group(group, child);
    CHECK(child->scene() == &b && child->parentItem() == group);
}

int main(int argc, char **argv) {
    qputenv("QT_QPA_PLATFORM", "offscreen");
    QApplication app(argc, argv);
    scene_orders();
    scene_removal();
    removal_in_own_handler();
    lists_trees_tables();
    layouts_and_documents();
    undo_stack();
    between_scenes();
    std::printf(failures == 0 ? "ok\n" : "%d failures\n", failures);
    return failures == 0 ? 0 : 1;
}
