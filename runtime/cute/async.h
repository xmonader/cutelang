// `async fn`, `await` and `sleep` on top of QCoro (https://qcoro.dev).
#pragma once

#include <QCoroSignal>
#include <QCoroTask>
#include <QCoroTimer>

#include <QtCore/QCoreApplication>
#include <QtCore/QEventLoop>
#include <QtCore/QThread>
#include <QtCore/QTimer>

#include <chrono>
#include <coroutine>
#include <initializer_list>
#include <optional>
#include <variant>
#include <memory>

#include "cute/runtime.h"

// GCC takes code after a `#line` of a `.cute` file for header code, and warns
// that a closure stored in a coroutine has no linkage.
#if defined(__GNUC__) && !defined(__clang__)
#pragma GCC diagnostic ignored "-Wsubobject-linkage"
#endif

namespace cute {

/// Thrown through a coroutine that must not go on, and through those that
/// await it, so that their frames are freed. Nothing catches it on the way:
/// no code of the program runs, only the destructors of what they hold.
struct Stopped {};

/// The objects an `async fn` works on. When one of them was deleted while the
/// function waited, the function never continues: `co_await guard.alive()`
/// ends it instead of returning.
class Guard {
public:
    Guard() = default;
    Guard(std::initializer_list<const QObject *> objects) {
        for (const QObject *object : objects) {
            if (object != nullptr) objects_.append(object);
        }
    }
    struct Alive {
        bool alive;
        bool await_ready() const noexcept { return true; }
        void await_suspend(std::coroutine_handle<>) const noexcept {}
        void await_resume() const {
            if (!alive) throw Stopped{};
        }
    };
    Alive alive() const {
        const auto gone = [](const QPointer<const QObject> &object) { return object.isNull(); };
        return {std::none_of(objects_.begin(), objects_.end(), gone)};
    }
    const QList<QPointer<const QObject>> &objects() const { return objects_; }

private:
    QList<QPointer<const QObject>> objects_;
};

/// The plain pointer an `async fn` returns can be deleted by a `deinit` as the
/// body ends. Declared first in the body, so this looks after all of them.
class Returning {
public:
    Returning() = default;
    Returning(const Returning &) = delete;
    Returning &operator=(const Returning &) = delete;
    ~Returning() {
        if (there_ && !there_()) fail("used a borrowed object that was already deleted");
    }
    template <class T> T *keep(T *object) {
        if (object != nullptr) {
            const Checked<T> held(object);
            there_ = [held] { return held.alive(); };
        }
        return object;
    }

private:
    std::function<bool()> there_;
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

/// A plain `fn` that meets an `async` requirement of an interface: the task
/// that awaiting it gives, done already.
template <class T> QCoro::Task<T> ready(T value) { co_return std::move(value); }
inline QCoro::Task<void> ready() { co_return; }

/// What a coroutine holds of `self` in a default method of an interface: an
/// instance of a class stays alive, and an object is watched.
template <class T> auto keep_self(T *object) {
    if constexpr (requires { object->shared_from_this(); }) {
        return object->shared_from_this();
    } else {
        return nullptr;
    }
}
template <class T> const QObject *watched_self(T *object) {
    if constexpr (std::is_base_of_v<QObject, T>) {
        return object;
    } else {
        return nullptr;
    }
}

/// A wait for a signal that also ends when the sender is deleted, which would
/// never emit, or one of the objects the function works on, after which it must
/// not go on anyway: the function stops there and its frame is freed.
template <class Awaiter> struct UntilDeleted {
    Awaiter signal;
    QPointer<QObject> sender;
    Guard guard{};
    bool stopped = false;
    std::unique_ptr<QObject> receiver{};

    bool await_ready() { return signal.await_ready(); }
    void await_suspend(std::coroutine_handle<> waiting) {
        // Connected after the signal, so that an emission that is queued
        // already arrives first, also of `destroyed` itself.
        signal.await_suspend(waiting);
        receiver = std::make_unique<QObject>();
        const auto stop = [this, waiting] {
            if (std::exchange(stopped, true)) return;
            waiting.resume();
        };
        const auto watch = [&](const QObject *object) {
            QObject::connect(object, &QObject::destroyed, receiver.get(), stop, Qt::QueuedConnection);
        };
        watch(sender.data());
        for (const QPointer<const QObject> &object : guard.objects()) {
            if (object.isNull()) {
                QMetaObject::invokeMethod(receiver.get(), stop, Qt::QueuedConnection);
            } else if (object.data() != sender.data()) {
                watch(object.data());
            }
        }
    }
    decltype(auto) await_resume() {
        if (stopped) throw Stopped{};
        return signal.await_resume();
    }
};

/// Awaits one emission of a signal that only `connect` can reach, as through an
/// interface. `T` is what the signal sends, or `void`.
template <class T, class Connect> struct Emission {
    Connect connect;
    std::optional<std::conditional_t<std::is_void_v<T>, std::monostate, T>> value{};
    std::shared_ptr<QMetaObject::Connection> link{};

    Emission(Connect connect) : connect(std::move(connect)) {}
    Emission(Emission &&) = default;
    Emission(const Emission &) = delete;
    /// The wait can end without the signal, which must not reach it then.
    ~Emission() {
        if (link) QObject::disconnect(*link);
    }

    bool await_ready() const noexcept { return false; }
    void await_suspend(std::coroutine_handle<> waiting) {
        link = std::make_shared<QMetaObject::Connection>();
        *link = connect([this, waiting, link = link](auto &&...args) {
            static_cast<void>(this); // unused when `T` is void
            QObject::disconnect(*link);
            if constexpr (!std::is_void_v<T>) value.emplace(std::forward<decltype(args)>(args)...);
            waiting.resume();
        });
    }
    T await_resume() {
        if constexpr (!std::is_void_v<T>) return std::move(*value);
    }
};
template <class T, class Connect>
UntilDeleted<Emission<T, Connect>> emission(QObject *sender, Connect connect, Guard guard = {}) {
    return {Emission<T, Connect>(std::move(connect)), sender, std::move(guard)};
}

/// Awaits one emission of a signal.
/// The awaiter of QCoro, without the two coroutines `qCoro` wraps around it,
/// which would stay suspended for a sender that is deleted.
template <class T, class Signal> struct SignalValue {
    QCoro::detail::QCoroSignal<T, Signal> inner;

    bool await_ready() const noexcept { return inner.await_ready(); }
    void await_suspend(std::coroutine_handle<> waiting) noexcept { inner.await_suspend(waiting); }
    auto await_resume() { return std::move(*inner.await_resume()); }
};

template <class T, class Signal> auto wait(T *sender, Signal signal, Guard guard = {}) {
    using Inner = QCoro::detail::QCoroSignal<T, Signal>;
    return UntilDeleted<SignalValue<T, Signal>>{
        {Inner(sender, std::move(signal), std::chrono::milliseconds{-1})}, sender, std::move(guard)};
}
template <class T, class Signal> auto wait(const Checked<T> &sender, Signal signal, Guard guard = {}) {
    return wait(static_cast<T *>(sender), signal, std::move(guard));
}

inline QCoro::Task<void> sleep(qint64 ms) {
    if (ms < 0) ms = 0;
    QTimer timer;
    timer.setSingleShot(true);
    timer.start(std::chrono::milliseconds(ms));
    co_await qCoro(timer).waitForTimeout();
}

/// The application of a program with `async fn main`, which `run_async` creates
/// before the body runs. `QApplication(args)` in such a program is this object,
/// not a second one, so nothing owns or deletes it.
template <class T> Owned<T> application() {
    T *app = qobject_cast<T *>(QCoreApplication::instance());
    if (app == nullptr) fail("the application object is gone");
    Owned<T> out(app);
    out.release();
    return out;
}

/// Set when a loop inside the one of `run_async` was ended. A quit stops both,
/// and `run_async` must go on if the body has more to wait for.
CUTE_ONE_PER_PROCESS inline bool &inner_loop_ended() {
    static bool value = false;
    return value;
}

/// `exec` of the application in such a program. After an `await` the loop is
/// running already, so this runs one inside it, which `exit` and `quit` end too.
inline int exec() {
    if (QThread::currentThread()->loopLevel() == 0) return QCoreApplication::exec();
    QEventLoop loop;
    const int code = loop.exec();
    inner_loop_ended() = true;
    return code;
}

template <class T> QCoro::Task<void> finish(QCoro::Task<T> (*start)(), int *code, bool *done) {
    try {
        if constexpr (std::is_void_v<T>) {
            co_await start();
        } else {
            *code = static_cast<int>(co_await start());
        }
    } catch (const Stopped &) {
        // `main` waits for what will not come: the application goes on until
        // it is told to quit.
        co_return;
    }
    *done = true;
    QCoreApplication::exit(*code);
}

/// Runs `async fn main` and returns its exit code. The body runs as a plain
/// `main` would until it first waits, so an `exec` before that is the real one;
/// then the event loop runs until the body ends or the application quits.
template <class App, class T> int run_async(QCoro::Task<T> (*start)()) {
    App app(argc(), argv());
    int code = 0;
    bool done = false;
    const auto task = finish(start, &code, &done);
    if (done) return static_cast<int>(program_code(code));
    for (;;) {
        const int quit = QCoreApplication::exec();
        if (done) return static_cast<int>(program_code(code));
        if (!std::exchange(inner_loop_ended(), false)) return static_cast<int>(program_code(quit));
    }
}

} // namespace cute
