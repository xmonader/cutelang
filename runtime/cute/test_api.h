// `Test.*` and `SignalSpy` of test files, declared in bindings/qt6/Test.qapi and
// TestWidgets.qapi.
#pragma once

#include <QtTest/QSignalSpy>

#include <climits>

#include "cute/test.h"

namespace cute::test {

struct SignalSpy {
    std::shared_ptr<QSignalSpy> spy;

    qint64 count() const { return spy->count(); }
    bool wait(qint64 ms) const { return spy->wait(static_cast<int>(std::clamp<qint64>(ms, 0, INT_MAX))); }
    /// Argument `index` of emission `emission`, both counted from 0.
    /// The last two parameters are the caller's `.cute` line.
    QVariant arg(qint64 emission, qint64 index, const char *file = __builtin_FILE(),
                 int line = __builtin_LINE()) const {
        if (emission < 0 || emission >= spy->count() || index < 0 || index >= spy->at(emission).size()) {
            const QString message = QStringLiteral("SignalSpy.arg(%1, %2): the signal was emitted %3 time(s)")
                                        .arg(emission)
                                        .arg(index)
                                        .arg(spy->count());
            // No exception: this may be called where one would cross Qt.
            QTest::qFail(message.toUtf8().constData(), file, line);
            return QVariant();
        }
        return spy->at(emission).at(index);
    }
    void clear() const { spy->clear(); }
};

class QmlTest;

struct Test {
    /// Defined in "cute/test_qml.h".
    static QmlTest qml();

    template <class Signal>
    static SignalSpy spy(const typename QtPrivate::FunctionPointer<Signal>::Object *sender, Signal signal) {
        return {std::make_shared<QSignalSpy>(sender, signal)};
    }

    /// The signal of a value of an interface type.
    static SignalSpy spy(const QObject *sender, const QMetaMethod &signal) {
        return {std::make_shared<QSignalSpy>(sender, signal)};
    }

    /// A new empty directory, removed after the test.
    static QString tempDir() {
        auto dir = std::make_unique<QTemporaryDir>();
        if (!dir->isValid()) cute::fail("cannot create a temporary directory");
        const QString path = dir->path();
        state().dirs.push_back(std::move(dir));
        return path;
    }

#ifdef QT_WIDGETS_LIB
    static void click(QWidget *w, const QPoint &at = QPoint()) { QTest::mouseClick(w, Qt::LeftButton, {}, at); }
    static void doubleClick(QWidget *w, const QPoint &at = QPoint()) {
        QTest::mouseDClick(w, Qt::LeftButton, {}, at);
    }
    static void mousePress(QWidget *w, const QPoint &at = QPoint(), Qt::MouseButton button = Qt::LeftButton,
                           Qt::KeyboardModifiers modifiers = {}) {
        QTest::mousePress(w, button, modifiers, at);
    }
    /// The buttons held are those pressed and not yet released. `QTest` moves
    /// the system's cursor instead when none is, which offscreen does nothing.
    static void mouseMove(QWidget *w, const QPoint &at, Qt::KeyboardModifiers modifiers = {}) {
        QMouseEvent move(QEvent::MouseMove, at, w->mapToGlobal(at), Qt::NoButton, QTestPrivate::qtestMouseButtons,
                         modifiers);
        QCoreApplication::sendEvent(w, &move);
    }
    static void mouseRelease(QWidget *w, const QPoint &at = QPoint(), Qt::MouseButton button = Qt::LeftButton,
                             Qt::KeyboardModifiers modifiers = {}) {
        QTest::mouseRelease(w, button, modifiers, at);
    }
    static void type(QWidget *w, const QString &text) { QTest::keyClicks(w, text); }
    static void key(QWidget *w, Qt::Key key, Qt::KeyboardModifiers modifiers = {}) {
        QTest::keyClick(w, key, modifiers);
    }
#endif
};

} // namespace cute::test
