// The part of a test executable that `cutec` does not generate: failing
// assertions, printing values, and `assert stops`. Needs Qt Test.
#pragma once

#include <QtCore/QDebug>
#include <QtCore/QMutex>
#include <QtCore/QProcess>
#include <QtCore/QTemporaryDir>
#include <QtTest/QtTest>

#include <algorithm>
#include <cstdio>
#include <cstdlib>
#include <cxxabi.h>
#include <initializer_list>
#include <memory>
#include <typeinfo>
#include <utility>
#include <vector>

#ifdef Q_OS_UNIX
#include <sys/resource.h>
#endif
#ifdef Q_OS_LINUX
#include <sys/prctl.h>
#endif

#include "cute/runtime.h"

namespace cute::test {

/// Thrown by a failed `assert`. It unwinds to the end of the `setup`, test or
/// `cleanup` that is running; `cutec` allows no `assert` where Qt would be in
/// between.
struct Abort {};

// ----- printing values -----

template <class T> QString repr(const T &value);
template <class T> QString repr(T *object);
template <class T> QString repr(const std::shared_ptr<T> &object);
template <class T> QString repr(const std::optional<T> &value);
template <class T> QString repr(const QList<T> &list);
template <class T> QString repr(const QSet<T> &set);
template <class K, class V> QString repr(const QHash<K, V> &map);
template <class T, class E> QString repr(const cute::Result<T, E> &result);
template <class T> QString repr(const cute::Owned<T> &object);
template <class T> QString repr(const cute::Child<T> &object);
template <class T> QString repr(const cute::Checked<T> &object);
template <class T> QString repr(const cute::Weak<T> &object);
template <class T> QString repr(const QPointer<T> &object);
template <class I> QString repr(const cute::Any<I> &value);

inline QString quoted(const QString &text) {
    QString out = QStringLiteral("\"");
    for (const QChar c : text) {
        if (c == u'"' || c == u'\\') {
            out += u'\\';
            out += c;
        } else if (c == u'\n') {
            out += QStringLiteral("\\n");
        } else if (c == u'\t') {
            out += QStringLiteral("\\t");
        } else if (c == u'\r') {
            out += QStringLiteral("\\r");
        } else if (c.unicode() < 0x20 || c.unicode() == 0x7f) {
            out += QStringLiteral("\\u{%1}").arg(static_cast<int>(c.unicode()), 0, 16);
        } else {
            out += c;
        }
    }
    return out + u'"';
}

/// `Name(field: value, ...)`, for structs and enum cases.
inline QString record(const char *name, std::initializer_list<std::pair<const char *, QString>> fields) {
    QString out = QString::fromUtf8(name);
    const char *before = "(";
    for (const auto &[field, value] : fields) {
        out += QLatin1String(before) + QString::fromUtf8(field) + QStringLiteral(": ") + value;
        before = ", ";
    }
    return fields.size() == 0 ? out : out + u')';
}

/// The C++ name of a type, without needing its definition.
template <class T> QString type_name() {
    const char *mangled = typeid(T *).name();
    int status = 0;
    char *plain = abi::__cxa_demangle(mangled, nullptr, nullptr, &status);
    QString name = QString::fromUtf8(status == 0 ? plain : mangled);
    std::free(plain);
    if (name.endsWith(u'*')) name.chop(1);
    return name;
}

template <class T> QString repr(const T &value) {
    if constexpr (std::is_same_v<T, QString>) {
        return quoted(value);
    } else if constexpr (std::is_arithmetic_v<T>) {
        return cute::str(value);
    } else if constexpr (std::is_same_v<T, std::nullptr_t>) {
        return QStringLiteral("null");
    } else if constexpr (requires { cute_repr(value); }) {
        return cute_repr(value);
    } else if constexpr (std::is_same_v<T, cute::IntRange>) {
        const bool inclusive = value.inclusive;
        return QString::number(value.first) + QLatin1String(inclusive ? "..=" : "..") + QString::number(value.last);
    } else if constexpr (requires(QDebug debug) { debug << value; }) {
        QString out;
        QDebug(&out).nospace() << value;
        return out;
    } else {
        return u'<' + type_name<T>() + u'>';
    }
}

template <class T> QString repr(T *object) {
    if (object == nullptr) return QStringLiteral("null");
    if constexpr (std::is_convertible_v<T *, const QObject *>) {
        const QObject *base = object;
        // QML numbers the classes it makes, as in `Label_QMLTYPE_8`.
        QString type = QString::fromUtf8(base->metaObject()->className());
        for (const auto marker : {QLatin1String("_QMLTYPE_"), QLatin1String("_QML_")}) {
            if (const qsizetype at = type.indexOf(marker); at >= 0) type.truncate(at);
        }
        return type + u' ' + quoted(base->objectName());
    } else {
        return u'<' + type_name<T>() + u'>';
    }
}

/// A value of an interface type: the object by class and name, anything else
/// by the interface.
template <class I> QString repr(const cute::Any<I> &value) {
    I *held = value.data();
    if (held == nullptr) return QStringLiteral("null");
    if (const auto *object = dynamic_cast<const QObject *>(held)) return repr(object);
    return u'<' + type_name<I>() + u'>';
}
template <class T> QString repr(const std::shared_ptr<T> &object) { return repr(object.get()); }
template <class T> QString repr(const std::optional<T> &value) {
    return value ? repr(*value) : QStringLiteral("null");
}

template <class Range> QStringList reprs(const Range &values) {
    QStringList out;
    for (const auto &value : values) out.append(repr(value));
    return out;
}

template <class T> QString repr(const QList<T> &list) { return u'[' + reprs(list).join(u", ") + u']'; }

/// Hash containers have no order of their own; a message should not change
/// from run to run.
template <class T> QList<T> ordered(QList<T> values) {
    if constexpr (requires(const T &a, const T &b) { { a < b } -> std::convertible_to<bool>; }) {
        std::stable_sort(values.begin(), values.end(), [](const T &a, const T &b) { return a < b; });
    } else {
        std::stable_sort(values.begin(), values.end(), [](const T &a, const T &b) { return repr(a) < repr(b); });
    }
    return values;
}

template <class T> QString repr(const QSet<T> &set) {
    return QStringLiteral("Set[") + reprs(ordered(set.values())).join(u", ") + u']';
}

template <class K, class V> QString repr(const QHash<K, V> &map) {
    if (map.isEmpty()) return QStringLiteral("[:]");
    QStringList out;
    for (const K &key : ordered(map.keys())) out.append(repr(key) + QStringLiteral(": ") + repr(*map.constFind(key)));
    return u'[' + out.join(u", ") + u']';
}

template <class T, class E> QString repr(const cute::Result<T, E> &result) {
    const auto wrap = [](const char *name, const auto &value) {
        if constexpr (std::is_same_v<std::remove_cvref_t<decltype(value)>, std::monostate>) {
            return QString::fromUtf8(name) + QStringLiteral("()");
        } else {
            return QString::fromUtf8(name) + u'(' + repr(value) + u')';
        }
    };
    if (result.isOk()) return wrap("Ok", result.value());
    if (result.isErr()) return wrap("Err", result.error());
    return QStringLiteral("<Result>");
}

template <class T> QString repr(const cute::Owned<T> &object) { return repr(object.get()); }
template <class T> QString repr(const cute::Child<T> &object) { return repr(object.data()); }
template <class T> QString repr(const cute::Checked<T> &object) {
    // Printing a list for a message must not stop the program.
    return object.alive() ? repr(static_cast<T *>(object)) : QStringLiteral("<deleted>");
}
template <class T> QString repr(const cute::Weak<T> &object) { return repr(object.data()); }
template <class T> QString repr(const QPointer<T> &object) { return repr(object.data()); }

// ----- failing -----

[[noreturn]] inline void report(const QString &message, const char *file, int line) {
    QTest::qFail(message.toUtf8().constData(), file, line);
    throw Abort{};
}

inline QString described(const QString &condition, const QString &note) {
    return note.isNull() ? condition : condition + QStringLiteral(": ") + note;
}

[[noreturn]] inline void fail_check(const QString &condition, const QString &note, const char *file, int line) {
    report(described(condition, note), file, line);
}

[[noreturn]] inline void fail_compare(const QString &condition, const QString &note, const QString &left,
                                      const QString &right, const char *file, int line) {
    report(described(condition, note) + QStringLiteral("\n   left:  ") + left + QStringLiteral("\n   right: ") + right,
           file, line);
}

// ----- what QML complains about -----

/// Warnings of QML since they were last taken. A test with any fails.
struct QmlMessages {
    QMutex mutex;
    QStringList texts;
    QtMessageHandler previous = nullptr;
    bool watching = false;
};

inline QmlMessages &qml_messages() {
    static QmlMessages value;
    return value;
}

/// Errors of QML itself and of its JavaScript name their `.qml` file;
/// `console.warn` and `qmlWarning` have categories of their own.
inline bool from_qml(const QMessageLogContext &context, const QString &message) {
    const QLatin1StringView category(context.category != nullptr ? context.category : "");
    if (category == QLatin1String("qml") || category == QLatin1String("js") ||
        category.startsWith(QLatin1String("qt.qml")) || category.startsWith(QLatin1String("qt.quick"))) {
        return true;
    }
    const QString file = QString::fromUtf8(context.file != nullptr ? context.file : "");
    if (file.endsWith(u".qml") || file.endsWith(u".js") || file.endsWith(u".mjs")) return true;
    return (message.startsWith(u"qrc:") || message.startsWith(u"file:")) && message.contains(u".qml");
}

inline void watch_messages(QtMsgType type, const QMessageLogContext &context, const QString &message) {
    QmlMessages &seen = qml_messages();
    if ((type == QtWarningMsg || type == QtCriticalMsg) && from_qml(context, message)) {
        const QMutexLocker lock(&seen.mutex);
        seen.texts.append(message);
        return;
    }
    if (seen.previous != nullptr) seen.previous(type, context, message);
}

inline QStringList take_qml_messages() {
    QmlMessages &seen = qml_messages();
    const QMutexLocker lock(&seen.mutex);
    return std::exchange(seen.texts, {});
}

// ----- the life of one test -----

/// Exit code of a second run whose `assert stops` block did not stop.
inline constexpr int survived_code = 86;
/// Printed on stderr by a second run that reaches its block.
inline constexpr const char *reached_mark = "\ncute-test: reached the `assert stops` block\n";

struct State {
    /// `cleanup` of the file, or null.
    void (*cleanup)() = nullptr;
    /// How often each `assert stops` was met in this test.
    QHash<QByteArray, int> met;
    /// In a second run: the block to enter, as `site#count`.
    QByteArray target;
    bool entered = false;
    std::vector<std::unique_ptr<QTemporaryDir>> dirs;
};

inline State &state() {
    static State value;
    return value;
}

/// Runs before `main`.
inline bool prepare() {
    // Qt Test would start a debugger to print the stack of a crash.
    if (!qEnvironmentVariableIsSet("QTEST_DISABLE_STACK_DUMP")) qputenv("QTEST_DISABLE_STACK_DUMP", "1");
    // Tests need no display.
    if (!qEnvironmentVariableIsSet("QT_QPA_PLATFORM")) qputenv("QT_QPA_PLATFORM", "offscreen");
    state().target = qgetenv("CUTE_STOPS");
    if (!state().target.isEmpty()) {
        qunsetenv("CUTE_STOPS");
        // This run is meant to crash, and must leave no dump behind.
#ifdef Q_OS_LINUX
        prctl(PR_SET_DUMPABLE, 0);
#endif
#ifdef Q_OS_UNIX
        const rlimit none{0, 0};
        setrlimit(RLIMIT_CORE, &none);
#endif
    }
    return true;
}

template <class F> void run(F body) {
    try {
        body();
    } catch (const Abort &) {
    }
}

inline void begin(void (*cleanup)()) {
    state().cleanup = cleanup;
    state().met.clear();
    // Qt Test has put its own handler in place by now.
    take_qml_messages();
    if (!std::exchange(qml_messages().watching, true)) {
        qml_messages().previous = qInstallMessageHandler(watch_messages);
    }
}

inline void end() {
    if (auto *cleanup = std::exchange(state().cleanup, nullptr)) run(cleanup);
    if (bool (*jobs)() = jobs_after_test(); jobs != nullptr && !jobs()) {
        QTest::qFail("a background job of this test did not stop", "", 0);
    }
    state().dirs.clear();
    if (std::exchange(qml_messages().watching, false)) qInstallMessageHandler(qml_messages().previous);
    const QStringList messages = take_qml_messages();
    if (!messages.isEmpty()) {
        const QString text = QStringLiteral("QML reported:\n  ") + messages.join(u"\n  ");
        QTest::qFail(text.toUtf8().constData(), "", 0);
    }
}

// ----- assert stops -----

/// What a second run printed, indented. Of Qt Test's report only its failures
/// are kept.
inline QString printed(const QByteArray &report_and_errors) {
    QStringList lines;
    const QStringList all = QString::fromUtf8(report_and_errors).split(u'\n', Qt::SkipEmptyParts);
    for (const QString &line : all) {
        const bool frame = line.startsWith(u"*********") || line.startsWith(u"Config: ") ||
                           line.startsWith(u"PASS ") || line.startsWith(u"Totals: ");
        if (!frame) lines.append(QStringLiteral("    ") + line);
    }
    return lines.isEmpty() ? QStringLiteral("    (nothing)") : lines.join(u'\n').right(2000);
}

/// True in the second run of the test, which goes on into the block. The first
/// run starts that second one, checks how it ended and skips the block.
inline bool stops(const QString &wanted, const char *site, const char *file, int line) {
    State &s = state();
    const QByteArray key = site;
    const QByteArray here = key + '#' + QByteArray::number(++s.met[key]);
    if (!s.target.isEmpty()) {
        if (s.entered || here != s.target) return false;
        s.entered = true;
        std::fflush(stdout);
        std::fputs(reached_mark, stderr);
        std::fflush(stderr);
        return true;
    }
    QProcess child;
    QProcessEnvironment environment = QProcessEnvironment::systemEnvironment();
    environment.insert(QStringLiteral("CUTE_STOPS"), QString::fromUtf8(here));
    child.setProcessEnvironment(environment);
    const QString function = QString::fromUtf8(QTest::currentTestFunction());
    child.start(QCoreApplication::applicationFilePath(), {function, QStringLiteral("-nocrashhandler")});
    if (!child.waitForStarted()) report(QStringLiteral("cannot start a second run: ") + child.errorString(), file, line);
    if (!child.waitForFinished(30000)) {
        child.kill();
        child.waitForFinished();
        report(QStringLiteral("the `assert stops` block did not finish within 30 s"), file, line);
    }
    const QByteArray output = child.readAllStandardOutput();
    const QByteArray errors = child.readAllStandardError();
    const qsizetype mark = errors.indexOf(reached_mark);
    if (mark < 0) {
        report(QStringLiteral("the second run of this test never reached the `assert stops` block; it printed:\n") +
                   printed(output + errors),
               file, line);
    }
    const QByteArray after = errors.mid(mark + static_cast<qsizetype>(qstrlen(reached_mark)));
    const QString expected = QStringLiteral("expected the program to stop with ") + quoted(wanted);
    if (child.exitStatus() == QProcess::NormalExit) {
        if (child.exitCode() == survived_code) report(expected + QStringLiteral(", but it kept running"), file, line);
        report(expected + QStringLiteral(", but it exited with code %1").arg(child.exitCode()), file, line);
    }
    if (!after.contains(wanted.toUtf8())) report(expected + QStringLiteral(", but it printed:\n") + printed(after), file, line);
    return false;
}

/// The block of a second run ended without stopping the program.
[[noreturn]] inline void survived() {
    state().dirs.clear();
    std::fflush(nullptr);
    std::_Exit(survived_code);
}

} // namespace cute::test
