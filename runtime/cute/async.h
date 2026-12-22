// `async fn`, `await` and `sleep` on top of QCoro (https://qcoro.dev).
#pragma once

#include <QCoroSignal>
#include <QCoroTask>
#include <QCoroTimer>

#include <QtCore/QCoreApplication>
#include <QtCore/QTimer>

#include <chrono>
#include <memory>

#include "cute/runtime.h"

namespace cute {

/// Awaits one emission of a signal.
template <class T, class Signal> auto wait(T *sender, Signal signal) { return qCoro(sender, signal); }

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
