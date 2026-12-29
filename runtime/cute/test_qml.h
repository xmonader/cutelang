// `Test.qml()` of test files, declared in bindings/qt6/TestQml.qapi: the QML of
// the program under test in a window that tests can use. Needs Qt Quick.
#pragma once

#include <QtCore/QSet>
#include <QtGui/QKeyEvent>
#include <QtQml/QQmlComponent>
#include <QtQml/QQmlContext>
#include <QtQml/QQmlEngine>
#include <QtQuick/QQuickItem>
#include <QtQuick/QQuickWindow>

#include <climits>
#include <memory>

#include "cute/test_api.h"

namespace cute::test {

/// Tests draw without a GPU. Runs before `main`.
inline const bool quick_prepared = [] {
    if (!qEnvironmentVariableIsSet("QT_QUICK_BACKEND")) qputenv("QT_QUICK_BACKEND", "software");
    return true;
}();

inline int milliseconds(qint64 ms) { return static_cast<int>(std::clamp<qint64>(ms, 0, INT_MAX)); }

struct QmlScene {
    QQmlEngine engine;
    /// A window for a root that is an item.
    std::unique_ptr<QQuickWindow> frame;
    /// What `load` created, in the order of creation.
    std::vector<std::unique_ptr<QObject>> roots;
    std::vector<QQuickWindow *> windows;
    bool quit = false;

    QmlScene() {
        // An application would end here.
        QObject::connect(&engine, &QQmlEngine::quit, &engine, [this] { quit = true; });
        QObject::connect(&engine, &QQmlEngine::exit, &engine, [this] { quit = true; });
    }

    ~QmlScene() {
        // Objects go before the engine that made them.
        while (!roots.empty()) roots.pop_back();
        frame.reset();
    }
};

class QmlTest {
public:
    QmlTest() : scene(std::make_shared<QmlScene>()) {}

    void setContextProperty(const QString &name, QObject *object) const {
        scene->engine.rootContext()->setContextProperty(name, object);
    }

    QObject *load(const QString &module, const QString &type, const QHash<QString, QVariant> &properties = {},
                  const char *file = __builtin_FILE(), int line = __builtin_LINE()) const {
        QQmlComponent component(&scene->engine);
        component.loadFromModule(module, type);
        QVariantMap initial;
        for (auto it = properties.cbegin(); it != properties.cend(); ++it) initial.insert(it.key(), it.value());
        std::unique_ptr<QObject> object(component.isError() ? nullptr : component.createWithInitialProperties(initial));
        if (!object) {
            // The same text also reached the message handler.
            take_qml_messages();
            report(QStringLiteral("cannot create %1.%2:\n%3").arg(module, type, component.errorString().trimmed()), file,
                   line);
        }
        QObject *root = object.get();
        scene->roots.push_back(std::move(object));
        if (auto *window = qobject_cast<QQuickWindow *>(root)) {
            show(window, file, line);
        } else if (auto *item = qobject_cast<QQuickItem *>(root)) {
            framed(item, file, line);
        }
        settle(file, line);
        return root;
    }

    QObject *find(const QString &name, const char *file = __builtin_FILE(), int line = __builtin_LINE()) const {
        settle(file, line);
        const QList<QObject *> found = all(name);
        if (found.size() != 1) {
            report(found.isEmpty() ? QStringLiteral("no object is called %1").arg(quoted(name))
                                   : QStringLiteral("%1 objects are called %2").arg(found.size()).arg(quoted(name)),
                   file, line);
        }
        return found.first();
    }

    QList<QObject *> findAll(const QString &name, const char *file = __builtin_FILE(),
                             int line = __builtin_LINE()) const {
        settle(file, line);
        return all(name);
    }

    bool exists(const QString &name, const char *file = __builtin_FILE(), int line = __builtin_LINE()) const {
        settle(file, line);
        return !all(name).isEmpty();
    }

    void click(QObject *object, const char *file = __builtin_FILE(), int line = __builtin_LINE()) const {
        const auto [window, at] = middle(object, file, line);
        QTest::mouseClick(window, Qt::LeftButton, {}, at);
        settle(file, line);
    }

    void doubleClick(QObject *object, const char *file = __builtin_FILE(), int line = __builtin_LINE()) const {
        const auto [window, at] = middle(object, file, line);
        QTest::mouseDClick(window, Qt::LeftButton, {}, at);
        settle(file, line);
    }

    void mousePress(QObject *object, const QPoint &at = QPoint(), Qt::MouseButton button = Qt::LeftButton,
                    Qt::KeyboardModifiers modifiers = {}, const char *file = __builtin_FILE(),
                    int line = __builtin_LINE()) const {
        const auto [window, point] = pointIn(object, at, at.isNull(), file, line);
        QTest::mousePress(window, button, modifiers, point);
        settle(file, line);
    }

    void mouseMove(QObject *object, const QPoint &at, Qt::KeyboardModifiers modifiers = {},
                   const char *file = __builtin_FILE(), int line = __builtin_LINE()) const {
        const auto [window, point] = pointIn(object, at, false, file, line);
        QTest::mouseEvent(QTest::MouseMove, window, Qt::NoButton, modifiers, point);
        settle(file, line);
    }

    void mouseRelease(QObject *object, const QPoint &at = QPoint(), Qt::MouseButton button = Qt::LeftButton,
                      Qt::KeyboardModifiers modifiers = {}, const char *file = __builtin_FILE(),
                      int line = __builtin_LINE()) const {
        const auto [window, point] = pointIn(object, at, at.isNull(), file, line);
        QTest::mouseRelease(window, button, modifiers, point);
        settle(file, line);
    }

    /// Types into the item that has the focus.
    void type(const QString &text, const char *file = __builtin_FILE(), int line = __builtin_LINE()) const {
        QQuickWindow *window = active(file, line);
        for (qsizetype i = 0; i < text.size(); ++i) {
            const qsizetype length = text.at(i).isHighSurrogate() && i + 1 < text.size() ? 2 : 1;
            const QString character = text.mid(i, length);
            i += length - 1;
            QKeyEvent press(QEvent::KeyPress, 0, Qt::NoModifier, character);
            QKeyEvent release(QEvent::KeyRelease, 0, Qt::NoModifier, character);
            QCoreApplication::sendEvent(window, &press);
            QCoreApplication::sendEvent(window, &release);
        }
        settle(file, line);
    }

    void key(Qt::Key key, Qt::KeyboardModifiers modifiers = {}, const char *file = __builtin_FILE(),
             int line = __builtin_LINE()) const {
        QTest::keyClick(active(file, line), key, modifiers);
        settle(file, line);
    }

    /// Runs the event loop until `done` is true or `ms` have passed.
    template <class Condition>
    bool waitUntil(qint64 ms, Condition &&done, const char *file = __builtin_FILE(),
                   int line = __builtin_LINE()) const {
        const bool met = QTest::qWaitFor([&done] { return static_cast<bool>(done()); }, milliseconds(ms));
        settle(file, line);
        return met;
    }

    void wait(qint64 ms, const char *file = __builtin_FILE(), int line = __builtin_LINE()) const {
        QTest::qWait(milliseconds(ms));
        settle(file, line);
    }

    bool quitRequested() const { return scene->quit; }

    /// What the window shows, or the part of it that `object` covers.
    QImage grab(QObject *object = nullptr, const char *file = __builtin_FILE(), int line = __builtin_LINE()) const {
        settle(file, line);
        if (object == nullptr) {
            QQuickWindow *window = active(file, line);
            return window->grabWindow();
        }
        auto *item = qobject_cast<QQuickItem *>(object);
        if (item == nullptr || item->window() == nullptr) report(QStringLiteral("cannot grab: not an item in a window"), file, line);
        const QImage all = item->window()->grabWindow();
        const QRectF area = item->mapRectToScene(QRectF(0, 0, item->width(), item->height()));
        const qreal ratio = all.devicePixelRatio();
        return all.copy(QRectF(area.topLeft() * ratio, area.size() * ratio).toAlignedRect());
    }

private:
    std::shared_ptr<QmlScene> scene;

    /// Lets posted events and layouts happen, then fails the test if QML has
    /// complained.
    void settle(const char *file, int line) const {
        QCoreApplication::processEvents();
        for (QQuickWindow *window : scene->windows) {
            // Drawing a frame also lays out what a change has made dirty.
            if (window->isVisible()) window->grabWindow();
        }
        const QStringList messages = take_qml_messages();
        if (!messages.isEmpty()) report(QStringLiteral("QML reported:\n  ") + messages.join(u"\n  "), file, line);
    }

    void show(QQuickWindow *window, const char *file, int line) const {
        scene->windows.push_back(window);
        window->show();
        window->requestActivate();
        if (!QTest::qWaitForWindowExposed(window)) report(QStringLiteral("the window did not appear"), file, line);
        // Shortcuts work only in the active window.
        static_cast<void>(QTest::qWaitForWindowActive(window, 1000));
    }

    void framed(QQuickItem *item, const char *file, int line) const {
        if (!scene->frame) scene->frame = std::make_unique<QQuickWindow>();
        QQuickWindow *window = scene->frame.get();
        const int width = item->width() > 0 ? qCeil(item->width())
                                            : item->implicitWidth() > 0 ? qCeil(item->implicitWidth()) : 640;
        const int height = item->height() > 0 ? qCeil(item->height())
                                              : item->implicitHeight() > 0 ? qCeil(item->implicitHeight()) : 480;
        window->resize(width, height);
        item->setParentItem(window->contentItem());
        item->setSize(QSizeF(width, height));
        if (!window->isVisible()) show(window, file, line);
    }

    /// Objects and items called `name`, in what `load` created. An item's
    /// visual children are not always its `QObject` children.
    QList<QObject *> all(const QString &name) const {
        QList<QObject *> found;
        QList<QObject *> open;
        QSet<QObject *> seen;
        for (const auto &root : scene->roots) open.append(root.get());
        while (!open.isEmpty()) {
            QObject *object = open.takeFirst();
            if (object == nullptr || seen.contains(object)) continue;
            seen.insert(object);
            if (object->objectName() == name) found.append(object);
            open.append(object->children());
            if (auto *item = qobject_cast<QQuickItem *>(object)) {
                for (QQuickItem *child : item->childItems()) open.append(child);
            } else if (auto *window = qobject_cast<QQuickWindow *>(object)) {
                open.append(window->contentItem());
            }
        }
        return found;
    }

    QQuickWindow *active(const char *file, int line) const {
        for (auto it = scene->windows.rbegin(); it != scene->windows.rend(); ++it) {
            if ((*it)->isVisible()) return *it;
        }
        report(QStringLiteral("no window is open: `load` one first"), file, line);
    }

    std::pair<QQuickWindow *, QPoint> middle(QObject *object, const char *file, int line) const {
        settle(file, line);
        auto *item = qobject_cast<QQuickItem *>(object);
        const QString what = QStringLiteral("cannot use the mouse on ") + repr(object) + QStringLiteral(": ");
        if (item == nullptr) report(what + QStringLiteral("it is not an item"), file, line);
        if (item->window() == nullptr || !item->window()->isVisible()) {
            report(what + QStringLiteral("it is in no open window"), file, line);
        }
        if (!item->isVisible() || item->width() <= 0 || item->height() <= 0) {
            report(what + QStringLiteral("it is not visible"), file, line);
        }
        const QPoint at = item->mapToScene(QPointF(item->width() / 2, item->height() / 2)).toPoint();
        if (!QRect(QPoint(), item->window()->size()).contains(at)) {
            report(what + QStringLiteral("it is outside the window"), file, line);
        }
        return {item->window(), at};
    }

    /// The window of `object` and the point `at` of it there, or its middle.
    /// A drag may leave the item and the window, so only `middle` checks that.
    std::pair<QQuickWindow *, QPoint> pointIn(QObject *object, const QPoint &at, bool centred, const char *file,
                                              int line) const {
        const auto [window, centre] = middle(object, file, line);
        if (centred) return {window, centre};
        auto *item = static_cast<QQuickItem *>(object);
        return {window, item->mapToScene(at).toPoint()};
    }
};

inline QmlTest Test::qml() { return QmlTest(); }

} // namespace cute::test
