// The generated code, called from C++: a value that is only read stays in the
// buffer it was in.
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

    return failures;
}
