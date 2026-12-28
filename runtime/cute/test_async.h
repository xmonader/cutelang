// `async test`. Needs QCoro.
#pragma once

#include <QtCore/QEventLoop>
#include <QtCore/QTimer>

#include <exception>

#include "cute/async.h"
#include "cute/test.h"

namespace cute::test {

inline QCoro::Task<void> drive(QCoro::Task<void> (*start)(), bool *done, QEventLoop *loop) {
    try {
        co_await start();
    } catch (const Stopped &) {
        // The test waits for what will not come, and runs out of time.
        co_return;
    } catch (const Abort &) {
    } catch (const std::exception &error) {
        QTest::qFail(error.what(), __FILE__, __LINE__);
    }
    *done = true;
    loop->quit();
}

/// A test that is still waiting cannot be left behind: it could wake up inside a
/// later one. So the process ends, after `cleanup`. CTest runs each test in a
/// process of its own.
[[noreturn]] inline void give_up(const QString &message, const char *file, int line) {
    QTest::qFail(message.toUtf8().constData(), file, line);
    end();
    std::fflush(nullptr);
    std::_Exit(1);
}

inline void run_async(QCoro::Task<void> (*start)(), int ms, const char *file, int line) {
    QEventLoop loop;
    bool done = false;
    const auto task = drive(start, &done, &loop);
    if (done) return;
    QTimer::singleShot(ms, &loop, [ms, file, line] {
        give_up(QStringLiteral("timed out after %1 ms; the rest of this run is skipped").arg(ms), file, line);
    });
    loop.exec();
    if (!done) give_up(QStringLiteral("the event loop was stopped before the test finished"), file, line);
}

} // namespace cute::test
