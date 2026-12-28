// Jobs, streams, cancelling and the return to the main thread. Every `check`
// that fails is printed, and the program ends with 1.
#include <atomic>
#include <cstdio>

#include <QtCore/QElapsedTimer>
#include <QtCore/QEventLoop>
#include <QtCore/QThread>

#include "cute/background.h"

static int failed = 0;
#define check(what)                                                  \
    do {                                                             \
        if (!(what)) {                                               \
            std::printf("FAIL line %d: %s\n", __LINE__, #what);      \
            ++failed;                                                \
        }                                                            \
    } while (false)

static int threads() { return std::max(2, QThread::idealThreadCount()); }
static bool on_main() { return QThread::currentThread() == QCoreApplication::instance()->thread(); }

/// Keeps every thread of the pool busy until `open` is set.
static std::vector<cute::Job<void>> fill(std::atomic<bool> &open, std::atomic<int> &busy) {
    std::vector<cute::Job<void>> out;
    for (int i = 0; i < threads(); ++i) {
        out.push_back(cute::background([&open, &busy] {
            ++busy;
            while (!open && !cute::cancelled()) QThread::msleep(1);
        }));
    }
    while (busy < threads()) QThread::msleep(1);
    return out;
}

static QCoro::Task<void> results() {
    const QList<QString> words{QStringLiteral("a"), QStringLiteral("b"), QStringLiteral("c")};
    const auto joined = co_await cute::run_in_background([words] { return words.join(QLatin1Char('+')); });
    check(joined == QStringLiteral("a+b+c"));
    check(on_main());
    check(!cute::cancelled());

    const auto job = cute::background([] { return 42; });
    check(co_await job.result() == std::optional<int>(42));
    check(co_await job.result() == std::optional<int>(42));
    check(on_main());

    // A result that was there before the cancel is stale after it.
    job.cancel();
    check(!(co_await job.result()).has_value());

    int ran = 0;
    const auto unit = cute::background([&ran] { ++ran; });
    check(co_await unit.result());
    check(ran == 1);

    std::vector<cute::Job<int>> many;
    for (int i = 0; i < 500; ++i) many.push_back(cute::background([i] { return i; }));
    int sum = 0;
    for (const auto &one : many) sum += (co_await one.result()).value_or(-1000000);
    check(sum == 499 * 500 / 2);
}

static QCoro::Task<void> cancel_before_start() {
    std::atomic<bool> open{false};
    std::atomic<int> busy{0};
    const auto holders = fill(open, busy);
    std::atomic<bool> ran{false};
    const auto job = cute::background([&ran] { ran = true; });
    job.cancel();
    // The awaiter does not wait for the pool to get to the job.
    check(!co_await job.result());
    open = true;
    for (const auto &holder : holders) co_await holder.result();
    // Runs after the cancelled one, which the pool has passed by then.
    co_await cute::run_in_background([] {});
    check(!ran);
}

static QCoro::Task<void> cancel_while_awaited() {
    std::atomic<bool> seen{false};
    const auto job = cute::background([&seen] {
        while (!cute::cancelled()) QThread::msleep(1);
        seen = true;
    });
    QTimer::singleShot(20, [job] { job.cancel(); });
    check(!co_await job.result());
    check(on_main());
    co_await cute::run_in_background([] {});
    while (!seen) co_await cute::sleep(1);
}

static QCoro::Task<void> dropped_handle() {
    std::atomic<bool> seen{false};
    std::atomic<bool> started{false};
    {
        const auto job = cute::background([&] {
            started = true;
            while (!cute::cancelled()) QThread::msleep(1);
            seen = true;
        });
        const auto copy = job;
        while (!started) co_await cute::sleep(1);
    }
    while (!seen) co_await cute::sleep(1);
}

static QCoro::Task<void> pieces() {
    constexpr int count = 100000;
    const auto stream = cute::stream<int>([](cute::Sink<int> out) {
        out.setLimit(16);
        for (int i = 0; i < count; ++i) {
            if (!out.send(i)) return -1;
        }
        return count;
    });
    int next = 0;
    qsizetype most = 0;
    bool ordered = true;
    while (const auto batch = co_await stream.next()) {
        check(on_main());
        most = std::max(most, batch->size());
        for (const int i : *batch) ordered = ordered && i == next++;
    }
    check(ordered);
    check(next == count);
    check(most >= 1 && most <= 16);
    check(co_await stream.result() == std::optional<int>(count));
    check(!(co_await stream.next()).has_value());
}

/// A fast job must not keep the event loop from doing anything else.
static QCoro::Task<void> loop_goes_on() {
    const auto stream = cute::stream<int>([](cute::Sink<int> out) {
        while (out.send(1)) {
        }
    });
    int ticks = 0;
    QTimer timer;
    QObject::connect(&timer, &QTimer::timeout, [&ticks] { ++ticks; });
    timer.start(1);
    QElapsedTimer time;
    time.start();
    while (time.elapsed() < 100) co_await stream.next();
    check(ticks > 5);
    stream.cancel();
    check(!(co_await stream.next()).has_value());
}

static QCoro::Task<void> cancel_during_send() {
    std::atomic<int> sent{0};
    std::atomic<bool> ended{false};
    const auto stream = cute::stream<int>([&](cute::Sink<int> out) {
        out.setLimit(2);
        while (out.send(1)) ++sent;
        check(cute::cancelled());
        check(!out.send(2));
        ended = true;
    });
    while (sent < 2) co_await cute::sleep(1);
    co_await cute::sleep(10); // the job is waiting for room by now
    stream.cancel();
    check(!(co_await stream.next()).has_value());
    while (!ended) co_await cute::sleep(1);
    check(sent == 2);
}

/// Jobs that wait for their reader give their threads to others.
static QCoro::Task<void> blocked_senders_do_not_starve() {
    std::vector<cute::Stream<int, void>> streams;
    std::atomic<int> full{0};
    for (int i = 0; i < threads() * 2; ++i) {
        streams.push_back(cute::stream<int>([&full](cute::Sink<int> out) {
            out.setLimit(1);
            out.send(1);
            ++full;
            out.send(2);
        }));
    }
    co_await cute::run_in_background([] {});
    while (full < threads() * 2) co_await cute::sleep(1);
    // Reading one by one lets each go on.
    int total = 0;
    for (const auto &stream : streams) {
        while (const auto batch = co_await stream.next()) {
            for (const int i : *batch) total += i;
        }
    }
    check(total == 3 * threads() * 2);
}

static QCoro::Task<void> result_throws_pieces_away() {
    const auto stream = cute::stream<int>([](cute::Sink<int> out) {
        out.setLimit(1);
        for (int i = 0; i < 1000; ++i) {
            if (!out.send(i)) return 0;
        }
        return 1;
    });
    check(co_await stream.result() == std::optional<int>(1));
}

static QCoro::Task<void> strings_in_a_stream() {
    const QString stem = QStringLiteral("a string long enough to live on the heap ");
    const auto stream = cute::stream<QString>([stem](cute::Sink<QString> out) {
        for (int i = 0; i < 2000; ++i) out.send(stem + QString::number(i));
    });
    int n = 0;
    while (const auto batch = co_await stream.next()) {
        for (const QString &line : *batch) check(line == stem + QString::number(n++));
    }
    check(n == 2000);
}

// ----- the object that the awaiting function works on is deleted -----

static std::atomic<int> saw_cancel{0};
static int went_on = 0;
static int destroyed_locals = 0;
struct Local {
    ~Local() { ++destroyed_locals; }
};

static void until_cancelled() {
    while (!cute::cancelled()) QThread::msleep(1);
    ++saw_cancel;
}

static QCoro::Task<void> waits_for_result(QObject *self) {
    const cute::Guard cute_guard{self};
    Local local;
    co_await cute::run_in_background(cute_guard, &until_cancelled);
    ++went_on;
}
static QCoro::Task<void> waits_with_handle(QObject *self) {
    const cute::Guard cute_guard{self};
    Local local;
    const auto job = cute::background(&until_cancelled);
    co_await job.result(cute_guard);
    co_await cute_guard.alive();
    ++went_on;
}
static QCoro::Task<void> waits_in_next(QObject *self) {
    const cute::Guard cute_guard{self};
    Local local;
    const auto stream = cute::stream<int>([](cute::Sink<int>) { until_cancelled(); });
    co_await stream.next(cute_guard);
    co_await cute_guard.alive();
    ++went_on;
}

static QCoro::Task<void> deleted_while_waiting() {
    for (auto *wait : {&waits_for_result, &waits_with_handle, &waits_in_next}) {
        auto *object = new QObject;
        wait(object);
        co_await cute::sleep(10);
        delete object;
    }
    while (saw_cancel < 3 || destroyed_locals < 3) co_await cute::sleep(1);
    check(went_on == 0);
}

static QCoro::Task<void> printing() {
    std::vector<cute::Job<void>> all;
    for (int i = 0; i < 4; ++i) {
        all.push_back(cute::background([] {
            for (int n = 0; n < 50; ++n) cute::print(QStringLiteral("from a job"));
        }));
    }
    for (const auto &job : all) co_await job.result();
}

static QCoro::Task<void> all(QEventLoop *loop) {
    co_await results();
    co_await cancel_before_start();
    co_await cancel_while_awaited();
    co_await dropped_handle();
    co_await pieces();
    co_await loop_goes_on();
    co_await cancel_during_send();
    co_await blocked_senders_do_not_starve();
    co_await result_throws_pieces_away();
    co_await strings_in_a_stream();
    co_await deleted_while_waiting();
    co_await printing();
    loop->quit();
}

/// An application that ends with jobs running cancels them and waits.
static std::atomic<int> stopped_at_end{0};
static void quit_with_jobs_running(int argc, char **argv) {
    QCoreApplication app(argc, argv);
    std::atomic<int> started{0};
    const auto running = cute::background([&started] {
        ++started;
        while (!cute::cancelled()) QThread::msleep(1);
        ++stopped_at_end;
    });
    const auto sending = cute::stream<int>([&started](cute::Sink<int> out) {
        ++started;
        out.setLimit(1);
        while (out.send(1)) {
        }
        ++stopped_at_end;
    });
    while (started < 2) QThread::msleep(1);
}

int main(int argc, char **argv) {
    {
        QCoreApplication app(argc, argv);
        QEventLoop loop;
        QTimer::singleShot(60000, [] {
            std::printf("FAIL: the tests did not end\n");
            std::fflush(stdout);
            std::_Exit(1);
        });
        const auto task = all(&loop);
        loop.exec();
    }
    // Twice: the end of one application leaves the next one able to run jobs.
    quit_with_jobs_running(argc, argv);
    check(stopped_at_end == 2);
    quit_with_jobs_running(argc, argv);
    check(stopped_at_end == 4);
    std::printf(failed == 0 ? "all job tests passed\n" : "job tests failed\n");
    return failed == 0 ? 0 : 1;
}
