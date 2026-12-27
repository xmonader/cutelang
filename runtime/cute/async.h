// `async fn`, `await` and `sleep` on top of QCoro (https://qcoro.dev).
#pragma once

#include <QCoroSignal>
#include <QCoroTask>
#include <QCoroTimer>

#include <QtCore/QCoreApplication>
#include <QtCore/QTimer>

#include <chrono>
#include <coroutine>
#include <initializer_list>
#include <memory>

#include "cute/runtime.h"

// GCC takes code after a `#line` of a `.cute` file for header code, and warns
// that a closure stored in a coroutine has no linkage.
#if defined(__GNUC__) && !defined(__clang__)
#pragma GCC diagnostic ignored "-Wsubobject-linkage"
#endif

namespace cute {

/// The objects an `async fn` works on. When one of them was deleted while the
/// function waited, the function never continues: `co_await guard.alive()`
/// suspends for good instead of returning.
class Guard {
public:
    Guard(std::initializer_list<const QObject *> objects) {
        for (const QObject *object : objects) {
            if (object != nullptr) objects_.append(object);
        }
    }
    struct Alive {
        bool ready;
        bool await_ready() const noexcept { return ready; }
        void await_suspend(std::coroutine_handle<>) const noexcept {}
        void await_resume() const noexcept {}
    };
    Alive alive() const {
        const auto gone = [](const QPointer<const QObject> &object) { return object.isNull(); };
        return {std::none_of(objects_.begin(), objects_.end(), gone)};
    }

private:
    QList<QPointer<const QObject>> objects_;
};

/// The result of an `async` generic function whose `T` may be an object: the
/// plain pointer, as other functions return it.
template <class T> struct Plain {
    using type = T;
};
template <class T> struct Plain<Checked<T>> {
    using type = T *;
};
template <class T> struct Plain<Weak<T>> {
    using type = T *;
};
template <class T> using plain_t = typename Plain<T>::type;

/// What a `Guard` watches of a value whose type a generic function does not
/// know: the QObject it refers to, or nothing.
template <class T> const QObject *watched(const T &) { return nullptr; }
template <class T> const QObject *watched(const Checked<T> &object) {
    if constexpr (std::is_base_of_v<QObject, T>) {
        return static_cast<T *>(object);
    } else {
        return nullptr;
    }
}
template <class T> const QObject *watched(const Weak<T> &object) {
    if constexpr (std::is_base_of_v<QObject, T>) {
        return object.data();
    } else {
        return nullptr;
    }
}

/// What `co_return` is given. QCoro moves what it names, also out of an lvalue
/// that lives on, so a value that can be copied goes as `const &`.
template <class T> decltype(auto) returned(T &&value) {
    if constexpr (std::is_lvalue_reference_v<T> && std::is_copy_constructible_v<std::remove_reference_t<T>>) {
        return std::as_const(value);
    } else {
        return std::forward<T>(value);
    }
}

/// Awaits one emission of a signal.
template <class T, class Signal> auto wait(T *sender, Signal signal) { return qCoro(sender, signal); }
template <class T, class Signal> auto wait(const Checked<T> &sender, Signal signal) {
    return qCoro(static_cast<T *>(sender), signal);
}

inline QCoro::Task<void> sleep(qint64 ms) {
    if (ms < 0) ms = 0;
    QTimer timer;
    timer.setSingleShot(true);
    timer.start(std::chrono::milliseconds(ms));
    co_await qCoro(timer).waitForTimeout();
}

template <class T> QCoro::Task<void> exit_after(QCoro::Task<T> (*start)()) {
    if constexpr (std::is_void_v<T>) {
        co_await start();
        QCoreApplication::exit(0);
    } else {
        QCoreApplication::exit(static_cast<int>(co_await start()));
    }
}

/// Runs `async fn main` on an event loop and returns its exit code.
template <class T> int run_async(QCoro::Task<T> (*start)()) {
    QCoreApplication app(argc(), argv());
    // From the event loop: `exit()` has no effect before `exec()`.
    QTimer::singleShot(0, &app, [start] { exit_after(start); });
    return app.exec();
}

} // namespace cute
