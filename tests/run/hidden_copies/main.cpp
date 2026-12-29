// The generated code, called from C++: a value that is only read stays in the
// buffer it was in, and `+=` grows the buffer it has.
#include "probe.cute.h"

#include <cstdio>

static int failures = 0;
static void check(bool ok, const char *what) {
    std::printf("%s %s\n", what, ok ? "same" : "COPIED");
    std::fflush(stdout);
    failures += ok ? 0 : 1;
}

int main() {
    const QList<qint64> xs{1, 2, 3};
    check(cute_fn::index_param(xs).constData() == xs.constData(), "index of a parameter");
    check(cute_fn::alias(xs).constData() == xs.constData(), "index of a second name");
    check(cute_fn::loops(xs).constData() == xs.constData(), "loops and a closure");

    Table table;
    table.rows = {QList<qint64>{1, 2}, QList<qint64>{3}};
    table.names = {QStringLiteral("ab"), QStringLiteral("cd")};
    const Table nested = cute_fn::nested(table);
    check(nested.rows.constData() == table.rows.constData() && nested.names.constData() == table.names.constData() &&
              nested.rows.at(0).constData() == table.rows.at(0).constData(),
          "nested lists in a struct");

    const QHash<QString, QList<qint64>> map{{QStringLiteral("a"), xs}};
    check(cute_fn::map_read(map).isSharedWith(map), "a map");
    check(cute_fn::optional_read(xs)->constData() == xs.constData(), "an optional with `!`");
    check(cute_fn::matched(Holder{Holder::Items{xs}}, xs).constData() == xs.constData(), "match");

    const QByteArray bytes("abc");
    QByteArray held = bytes;
    held.detach();
    check(cute_fn::bytes(held).constData() == held.constData(), "a byte array");

    Store store;
    store.xs = xs;
    store.table = table;
    store.peek();
    check(store.xs.constData() == xs.constData() && store.table.rows.constData() == table.rows.constData(),
          "fields of a class");

    store.rows = {QString()};
    store.table = Table{{QList<qint64>()}, {QString()}};
    store.named.insert(QStringLiteral("k"), QString());
    store.text.reserve(100);
    store.numbers.reserve(100);
    store.raw.reserve(100);
    store.rows[0].reserve(100);
    store.table.names[0].reserve(100);
    store.table.rows[0].reserve(100);
    store.named[QStringLiteral("k")].reserve(100);
    // The room that was reserved stays when the buffer is grown where it is.
    const auto grown = [](const auto &value, const void *before) {
        return value.constData() == before && value.capacity() >= 100;
    };
    const void *before[] = {store.text.constData(),
                            store.numbers.constData(),
                            store.raw.constData(),
                            store.rows.at(0).constData(),
                            store.table.names.at(0).constData(),
                            store.table.rows.at(0).constData(),
                            store.named.value(QStringLiteral("k")).constData()};
    for (int i = 0; i < 5; ++i) store.grow();
    check(grown(store.text, before[0]), "`+=` on a String field");
    check(grown(store.numbers, before[1]), "`+=` on a list field");
    check(grown(store.raw, before[2]), "`+=` on a QByteArray field");
    check(grown(store.rows.at(0), before[3]), "`+=` on an element");
    check(grown(store.table.names.at(0), before[4]), "`+=` in a struct");
    check(grown(store.table.rows.at(0), before[5]), "`+=` on a nested list");
    check(store.named.value(QStringLiteral("k")).constData() == before[6] &&
              store.named.value(QStringLiteral("k")).capacity() >= 100,
          "`+=` on a map entry");
    std::printf("%s %lld %s\n", qPrintable(store.text.left(9)), static_cast<long long>(store.numbers.size()),
                qPrintable(store.rows.at(0).left(4)));
    return failures;
}
