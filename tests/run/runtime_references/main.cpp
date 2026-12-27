// The element types of lists, sets, maps and generic classes, used directly.
// `tests/run` programs cover them through Cute code; this covers what needs
// C++: equality and hashing of deleted objects, and reused memory.
#include <cute/runtime.h>

#include <new>

namespace {

struct Item {
    virtual ~Item() = default;
    int value = 1;
};
class Node : public QObject {
public:
    int value = 2;
};

static_assert(std::is_same_v<cute::nullable<cute::Checked<Node>>, cute::Weak<Node>>);
static_assert(std::is_same_v<cute::nullable<cute::Weak<Node>>, cute::Weak<Node>>);
static_assert(std::is_same_v<cute::nullable<qint64>, std::optional<qint64>>);

void say(const char *what, bool holds) { cute::print(QString::fromLatin1(what) + u' ' + cute::str(holds)); }

void qobjects() {
    auto *a = new Node;
    auto *b = new Node;
    QList<cute::Checked<Node>> list{a, b, a};
    const QSet<cute::Checked<Node>> set{a, b, a};
    say("identity", list.indexOf(b) == 1 && list.contains(a) && set.size() == 2 && set.contains(a));
    const cute::Checked<Node> first = list.at(0);
    delete a;
    say("dead stays", list.size() == 3 && set.size() == 2 && !first.alive());
    say("dead equals itself", list.at(0) == list.at(2) && set.contains(first) && list.contains(first));
    say("dead is no live one", !(list.at(0) == b) && !(list.at(0) == list.at(1)) && list.indexOf(b) == 1);
    say("dead is null", list.at(0) == nullptr && !(list.at(1) == nullptr));
    cute::check(list.at(1));
    say("removed", list.removeOne(first) && list.size() == 2);

    QList<cute::Weak<Node>> weak{b, new Node, nullptr};
    delete static_cast<Node *>(weak.at(1));
    say("weak reads null", weak.size() == 3 && weak.at(1).data() == nullptr && weak.contains(nullptr));
    say("live", cute::live(weak).size() == 1 && cute::live(weak).at(0) == b);
    say("nulls removed", weak.removeAll(nullptr) == 2 && weak.size() == 1);

    const QList<Node *> raw{b, nullptr};
    const auto held = cute::cast<QList<cute::Weak<Node>>>(raw);
    say("to Qt and back", cute::cast<QList<Node *>>(held) == raw);
    const auto nested = cute::cast<QList<QList<cute::Checked<QObject>>>>(QList<QList<Node *>>{{b}});
    say("nested", nested.at(0).at(0) == b);
    say("first of a list", cute::first(list) == b && cute::unwrap(cute::first(list), "null")->value == 2);
    delete b;
    say("lookup of a deleted value", cute::lookup(QHash<int, cute::Checked<Node>>{{1, list.at(0)}}, 1) == nullptr);
}

void plain_objects() {
    // Two objects one after the other in the same memory, as the allocator may
    // place them.
    alignas(cute::Tracked<Item>) static unsigned char memory[sizeof(cute::Tracked<Item>)];
    auto *old = new (memory) cute::Tracked<Item>;
    const cute::Checked<Item> before(old);
    QHash<cute::Checked<Item>, int> map{{before, 1}};
    old->~Tracked();
    say("dead token", !before.alive() && map.contains(before));
    auto *next = new (memory) cute::Tracked<Item>;
    const cute::Checked<Item> after(next);
    say("new object in old memory", !(before == after) && !map.contains(after));
    map.insert(after, 2);
    next->~Tracked();
    // Both are dead and share an address, and are still two keys.
    say("two dead keys", map.size() == 2 && !(before == after) && map.value(before) == 1 && map.value(after) == 2);
    map.reserve(1000);
    say("after rehash", map.size() == 2 && map.value(before) == 1 && map.value(after) == 2);
}

/// Qt creates items that have no token; one is recorded when Cute takes
/// ownership of it. References from before and after are to the same object.
void recorded_later() {
    auto *item = new Item;
    const cute::Checked<Item> before(item);
    cute::Owned<Item> owner = cute::own(item);
    const cute::Checked<Item> after(item);
    say("same before and after", before == after && QList<cute::Checked<Item>>{before}.contains(after));
}

} // namespace

int main() {
    qobjects();
    plain_objects();
    recorded_later();
    return 0;
}
