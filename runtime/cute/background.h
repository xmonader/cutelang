// Jobs: `background f(x)` runs `f` on a thread of a pool of its own. Arguments
// are copies held by the job, results and pieces of a stream are copied back,
// and a coroutine that waits for them resumes on the main thread.
//
// Qt is not built with ThreadSanitizer, which therefore sees neither `QMutex`
// nor Qt's event queue. So every handoff of data goes through a `std::mutex`,
// including the list of jobs to start and the list of jobs that have news; what
// is given to Qt (a runnable, a queued call) carries nothing.
#pragma once

#include <QtCore/QCoreApplication>
#include <QtCore/QEvent>
#include <QtCore/QList>
#include <QtCore/QRunnable>
#include <QtCore/QThread>
#include <QtCore/QThreadPool>

#include <atomic>
#include <chrono>
#include <condition_variable>
#include <coroutine>
#include <cstdio>
#include <cstdlib>
#include <deque>
#include <functional>
#include <memory>
#include <mutex>
#include <optional>
#include <type_traits>
#include <utility>
#include <variant>
#include <vector>

#include "cute/async.h"
#include "cute/job.h"

namespace cute {
namespace jobs {

class State;
inline void at_end();

/// The job that runs on this thread, if one does.
CUTE_ONE_PER_PROCESS inline State *&current() {
    static thread_local State *state = nullptr;
    return state;
}

/// What a value of a job that returns nothing is.
template <class R> using Stored = std::conditional_t<std::is_void_v<R>, std::monostate, R>;

/// Everything the threads share. Never destroyed: a job that does not stop may
/// use it while the process ends.
struct Runtime {
    std::mutex mutex;
    std::condition_variable idle;
    std::deque<std::function<void()>> pending;
    /// Jobs a thread has taken and not finished with.
    int running = 0;
    /// Every job that may still run, to cancel them at the end.
    std::vector<std::weak_ptr<State>> live;
    /// Jobs with news for the main thread.
    std::vector<std::shared_ptr<State>> ready;
    bool posted = false;
    bool hooked = false;
    QThreadPool *pool = nullptr;
    QRunnable *taker = nullptr;
    /// Lives on the main thread and is what queued calls are made to.
    QObject *relay = nullptr;
};

CUTE_ONE_PER_PROCESS inline Runtime &runtime() {
    static Runtime *const value = new Runtime;
    return *value;
}

/// What one job, its handles and those that wait for it share.
class State : public std::enable_shared_from_this<State> {
public:
    virtual ~State() = default;

    bool cancelled() const { return cancelled_.load(std::memory_order_acquire); }

    /// Tells the job to stop, and those that wait that there is nothing to get.
    /// Also of a job that has finished: its result is stale then.
    void cancel() {
        bool waited = false;
        {
            const std::lock_guard<std::mutex> lock(mutex_);
            if (cancelled_.load(std::memory_order_relaxed)) return;
            cancelled_.store(true, std::memory_order_release);
            drop_pieces();
            waited = !waiters_.empty() || static_cast<bool>(reader_);
        }
        changed_.notify_all();
        if (waited) post();
    }

    /// The job's thread: the function has returned.
    void finish() {
        {
            const std::lock_guard<std::mutex> lock(mutex_);
            finished_ = true;
        }
        post();
    }

    /// The main thread: resumes what can go on. No lock is held while it runs.
    void wake() {
        std::vector<std::coroutine_handle<>> go;
        {
            const std::lock_guard<std::mutex> lock(mutex_);
            if (finished_ || cancelled()) go.swap(waiters_);
            if (reader_ && has_news()) go.push_back(std::exchange(reader_, {}));
        }
        for (const std::coroutine_handle<> waiting : go) waiting.resume();
    }

    /// Waits for the end of the job. False when it is over already.
    bool wait_for_end(std::coroutine_handle<> waiting) {
        const std::lock_guard<std::mutex> lock(mutex_);
        if (finished_ || cancelled()) return false;
        waiters_.push_back(waiting);
        return true;
    }

    /// Queues the job for the news it has.
    void post() {
        Runtime &rt = runtime();
        const std::lock_guard<std::mutex> lock(rt.mutex);
        if (!posted_) {
            posted_ = true;
            rt.ready.push_back(shared_from_this());
        }
        if (rt.posted || rt.relay == nullptr) return;
        rt.posted = true;
        // An event with no content, made and freed by Qt. A queued call of a
        // function would be an object written here and read there through a
        // lock the sanitizer does not see.
        QCoreApplication::postEvent(rt.relay, new QEvent(QEvent::User));
    }

    /// With the mutex of `Runtime` held: no news is queued for this job now.
    void forget() { posted_ = false; }

protected:
    /// Both with `mutex_` held.
    virtual void drop_pieces() {}
    virtual bool has_news() const { return finished_ || cancelled(); }

    mutable std::mutex mutex_;
    /// A sender waits on this for room.
    std::condition_variable changed_;
    bool finished_ = false;
    std::coroutine_handle<> reader_;

private:
    friend class Relay;
    static void drain() {
        std::vector<std::shared_ptr<State>> news;
        {
            Runtime &rt = runtime();
            const std::lock_guard<std::mutex> lock(rt.mutex);
            news.swap(rt.ready);
            rt.posted = false;
            for (const std::shared_ptr<State> &state : news) state->posted_ = false;
        }
        for (const std::shared_ptr<State> &state : news) state->wake();
    }

    std::atomic<bool> cancelled_{false};
    /// Guarded by the mutex of `Runtime`.
    bool posted_ = false;
    std::vector<std::coroutine_handle<>> waiters_;
};

/// What the events that say "there is news" are sent to.
class Relay : public QObject {
public:
    bool event(QEvent *event) override {
        if (event->type() != QEvent::User) return QObject::event(event);
        State::drain();
        return true;
    }
};

/// The job's result, set once before `finish`.
template <class R> class Result : public State {
public:
    void set(Stored<R> value) {
        const std::lock_guard<std::mutex> lock(mutex_);
        value_.emplace(std::move(value));
    }
    /// Nothing when the job was cancelled.
    std::optional<Stored<R>> get() const {
        const std::lock_guard<std::mutex> lock(mutex_);
        if (cancelled()) return std::nullopt;
        return value_;
    }

private:
    std::optional<Stored<R>> value_;
};

/// The queue of a stream.
template <class P, class R> class Pieces : public Result<R> {
public:
    bool send(P piece) {
        std::unique_lock<std::mutex> lock(this->mutex_);
        const auto room = [this] {
            return this->cancelled() || discard_ || static_cast<qint64>(queue_.size()) < limit_;
        };
        if (!room()) {
            // A job that waits for its reader gives its place in the pool to
            // another job, which a slow reader would otherwise starve.
            QThreadPool *const pool = runtime().pool;
            pool->releaseThread();
            this->changed_.wait(lock, room);
            pool->reserveThread();
        }
        if (this->cancelled()) return false;
        if (discard_) return true;
        queue_.push_back(std::move(piece));
        const bool wanted = static_cast<bool>(this->reader_);
        lock.unlock();
        if (wanted) this->post();
        return true;
    }

    void set_limit(qint64 limit) {
        if (limit < 1) fail("the limit of a `Sink` must be at least 1");
        {
            const std::lock_guard<std::mutex> lock(this->mutex_);
            limit_ = limit;
        }
        this->changed_.notify_all();
    }

    /// Nobody reads the pieces from now on: they are thrown away, and `send`
    /// no longer waits.
    void discard() {
        {
            const std::lock_guard<std::mutex> lock(this->mutex_);
            discard_ = true;
            queue_.clear();
        }
        this->changed_.notify_all();
        this->post();
    }

    void wait_for_pieces(std::coroutine_handle<> waiting) {
        bool news = false;
        {
            const std::lock_guard<std::mutex> lock(this->mutex_);
            if (this->reader_) fail("two coroutines wait in `next` of one stream");
            this->reader_ = waiting;
            news = has_news();
        }
        // Also with pieces at hand this goes through the event loop, which a
        // fast job would otherwise keep from doing anything else.
        if (news) this->post();
    }

    /// Everything that is queued, or nothing when no more is to come.
    std::optional<QList<P>> take() {
        std::optional<QList<P>> out;
        {
            const std::lock_guard<std::mutex> lock(this->mutex_);
            if (this->cancelled() || queue_.empty()) return std::nullopt;
            out.emplace();
            out->reserve(static_cast<qsizetype>(queue_.size()));
            for (P &piece : queue_) out->append(std::move(piece));
            queue_.clear();
        }
        this->changed_.notify_all();
        return out;
    }

private:
    void drop_pieces() override { queue_.clear(); }
    bool has_news() const override {
        return !queue_.empty() || discard_ || this->finished_ || this->cancelled();
    }

    std::deque<P> queue_;
    qint64 limit_ = 1024;
    bool discard_ = false;
};

// ----- the pool -----

/// Cancels every job and waits for them, `ms` at most. False when one did not
/// stop in that time.
inline bool stop_all(int ms) {
    Runtime &rt = runtime();
    std::vector<std::weak_ptr<State>> live;
    {
        const std::lock_guard<std::mutex> lock(rt.mutex);
        live.swap(rt.live);
    }
    for (const std::weak_ptr<State> &state : live) {
        if (const std::shared_ptr<State> job = state.lock()) job->cancel();
    }
    std::unique_lock<std::mutex> lock(rt.mutex);
    return rt.idle.wait_for(lock, std::chrono::milliseconds(ms),
                            [&rt] { return rt.pending.empty() && rt.running == 0; });
}

/// After a test: ends its jobs and resumes what waits for them, so that
/// nothing of one test runs in the next.
inline bool end_test() {
    const bool stopped = stop_all(2000);
    QCoreApplication::sendPostedEvents(runtime().relay, QEvent::User);
    return stopped;
}

/// Runs before the application object is destroyed.
inline void at_end() {
    Runtime &rt = runtime();
    const bool stopped = stop_all(2000);
    {
        const std::lock_guard<std::mutex> lock(rt.mutex);
        rt.hooked = false;
        // Nobody waits any more; what is queued for the main thread goes.
        for (const std::shared_ptr<State> &state : rt.ready) state->forget();
        rt.ready.clear();
        rt.posted = false;
    }
    if (stopped) return;
    std::fputs("cute: a background job did not stop; ending the program\n", stderr);
    std::fflush(nullptr);
    std::_Exit(program_code_slot());
}

/// What a thread of the pool does: the job that waited longest.
inline void take_one() {
    Runtime &rt = runtime();
    std::function<void()> job;
    {
        const std::lock_guard<std::mutex> lock(rt.mutex);
        if (rt.pending.empty()) return;
        job = std::move(rt.pending.front());
        rt.pending.pop_front();
        ++rt.running;
    }
    job();
    // The copies the job holds are gone before it counts as done.
    job = nullptr;
    {
        const std::lock_guard<std::mutex> lock(rt.mutex);
        --rt.running;
    }
    rt.idle.notify_all();
}

/// The one runnable the pool is given, again for every job. Qt keeps the list
/// of what to run behind a lock the sanitizer does not see, so what goes through
/// it must not be written after the pool's threads were made.
class Taker : public QRunnable {
public:
    Taker() { setAutoDelete(false); }
    void run() override { take_one(); }
};

/// Called on the main thread only: a job cannot start a job.
inline void submit(const std::shared_ptr<State> &state, std::function<void()> work) {
    Runtime &rt = runtime();
    QCoreApplication *const app = QCoreApplication::instance();
    if (app == nullptr) fail("a background job needs an application object");
    // Those that wait resume on the main thread, which a coroutine never leaves.
    if (QThread::currentThread() != app->thread()) fail("a background job can only be started on the main thread");
    {
        const std::lock_guard<std::mutex> lock(rt.mutex);
        if (rt.pool == nullptr) {
            rt.taker = new Taker;
            rt.pool = new QThreadPool;
            rt.pool->setMaxThreadCount(std::max(2, QThread::idealThreadCount()));
            rt.pool->setStackSize(8 * 1024 * 1024);
            rt.relay = new Relay;
            rt.relay->moveToThread(app->thread());
        }
        if (!rt.hooked) {
            rt.hooked = true;
            qAddPostRoutine(at_end);
            jobs_after_test() = end_test;
        }
        std::erase_if(rt.live, [](const std::weak_ptr<State> &job) { return job.expired(); });
        rt.live.push_back(state);
        rt.pending.push_back(std::move(work));
    }
    rt.pool->start(rt.taker);
}

/// What the last copy of a handle does: the job is not wanted any more.
struct Owner {
    std::shared_ptr<State> state;
    ~Owner() { state->cancel(); }
};

/// Cancels a job when an object is deleted that the awaiting function works
/// on, and keeps watching for as long as this lives.
class Watching {
public:
    Watching() = default;
    Watching(const Watching &) = delete;
    Watching &operator=(const Watching &) = delete;
    ~Watching() {
        for (const QMetaObject::Connection &link : links_) QObject::disconnect(link);
    }
    void watch(const Guard &guard, const std::shared_ptr<State> &state) {
        const std::weak_ptr<State> job = state;
        for (const QPointer<const QObject> &object : guard.objects()) {
            if (object.isNull()) {
                state->cancel();
                continue;
            }
            // Only the job is told here: nothing may run while an object is
            // being destroyed. The coroutine resumes from the event loop.
            links_.push_back(QObject::connect(object.data(), &QObject::destroyed, runtime().relay, [job] {
                if (const std::shared_ptr<State> alive = job.lock()) alive->cancel();
            }, Qt::DirectConnection));
        }
    }

private:
    std::vector<QMetaObject::Connection> links_;
};

} // namespace jobs

/// Whether the job that runs this was cancelled. False outside a job.
inline bool cancelled() {
    const jobs::State *const state = jobs::current();
    return state != nullptr && state->cancelled();
}

/// What the function of a stream sends its pieces to.
template <class P> class Sink {
public:
    template <class R>
    explicit Sink(std::shared_ptr<jobs::Pieces<P, R>> pieces)
        : send_([pieces](P piece) { return pieces->send(std::move(piece)); }),
          limit_([pieces](qint64 n) { pieces->set_limit(n); }) {}
    /// Waits while the queue is full. False when the job was cancelled.
    bool send(P piece) const { return send_(std::move(piece)); }
    void setLimit(qint64 items) const { limit_(items); }

private:
    std::function<bool(P)> send_;
    std::function<void(qint64)> limit_;
};

/// The handle of a job. When its last copy goes, the job is cancelled.
template <class R> class Job {
public:
    /// What `await job` gives: whether it ran to its end, for a job that
    /// returns nothing, and otherwise its result or nothing.
    using Outcome = std::conditional_t<std::is_void_v<R>, bool, std::optional<jobs::Stored<R>>>;

    explicit Job(std::shared_ptr<jobs::Result<R>> state)
        : state_(state), owner_(std::make_shared<jobs::Owner>(state)) {}

    void cancel() const { state_->cancel(); }

    struct Awaiter {
        std::shared_ptr<jobs::Result<R>> state;
        std::shared_ptr<jobs::Owner> owner;
        const Guard *guard;
        jobs::Watching watching{};

        bool await_ready() const noexcept { return false; }
        bool await_suspend(std::coroutine_handle<> waiting) {
            if (guard != nullptr) watching.watch(*guard, state);
            return state->wait_for_end(waiting);
        }
        Outcome await_resume() const {
            if constexpr (std::is_void_v<R>) {
                return state->get().has_value();
            } else {
                return state->get();
            }
        }
    };
    /// `await job`, in a function that works on the objects of `guard`.
    Awaiter result(const Guard &guard) const { return {state_, owner_, &guard}; }
    Awaiter result() const { return {state_, owner_, nullptr}; }

private:
    std::shared_ptr<jobs::Result<R>> state_;
    std::shared_ptr<jobs::Owner> owner_;
};

/// The handle of a job that sends pieces of type `P` and then returns an `R`.
template <class P, class R> class Stream {
public:
    explicit Stream(std::shared_ptr<jobs::Pieces<P, R>> state) : state_(state), job_(state) {}

    void cancel() const { job_.cancel(); }

    struct Next {
        std::shared_ptr<jobs::Pieces<P, R>> state;
        Job<R> job;
        const Guard *guard;
        jobs::Watching watching{};

        bool await_ready() const noexcept { return false; }
        void await_suspend(std::coroutine_handle<> waiting) {
            if (guard != nullptr) watching.watch(*guard, state);
            state->wait_for_pieces(waiting);
        }
        std::optional<QList<P>> await_resume() const { return state->take(); }
    };
    /// The pieces that are there, or nothing when the job has ended and all
    /// were read, or when it was cancelled.
    Next next(const Guard &guard) const { return {state_, job_, &guard}; }
    Next next() const { return {state_, job_, nullptr}; }

    /// `await stream`: the result. Pieces that were not read are thrown away.
    typename Job<R>::Awaiter result(const Guard &guard) const {
        state_->discard();
        return job_.result(guard);
    }
    typename Job<R>::Awaiter result() const {
        state_->discard();
        return job_.result();
    }

private:
    std::shared_ptr<jobs::Pieces<P, R>> state_;
    Job<R> job_;
};

namespace jobs {

/// The job's thread: runs `work` as the job of `state`.
template <class R, class F> void perform(const std::shared_ptr<Result<R>> &state, F &work) {
    if (!state->cancelled()) {
        current() = state.get();
        number() = next_number();
        if constexpr (std::is_void_v<R>) {
            work();
            state->set({});
        } else {
            state->set(work());
        }
        current() = nullptr;
        number() = 0;
    }
    state->finish();
}

} // namespace jobs

/// `background f(x)`: `work` holds copies of the arguments.
template <class F> Job<std::invoke_result_t<F &>> background(F work) {
    using R = std::invoke_result_t<F &>;
    auto state = std::make_shared<jobs::Result<R>>();
    jobs::submit(state, [state, work = std::move(work)]() mutable { jobs::perform<R>(state, work); });
    return Job<R>(state);
}

/// `background f(x)` of a function whose last parameter is a `Sink<P>`.
template <class P, class F> auto stream(F work) {
    using R = std::invoke_result_t<F &, Sink<P>>;
    auto state = std::make_shared<jobs::Pieces<P, R>>();
    jobs::submit(state, [state, work = std::move(work)]() mutable {
        auto run = [&] { return work(Sink<P>(state)); };
        jobs::perform<R>(state, run);
    });
    return Stream<P, R>(state);
}

/// `await background f(x)`. Only the end of the program or of an object the
/// awaiting function works on cancels this job, so nothing comes back then:
/// the function stops, as after any other wait.
template <class F> class Run {
public:
    using R = std::invoke_result_t<F &>;
    Run(const Guard *guard, F work) : job_(background(std::move(work))), awaiter_{guard ? job_.result(*guard) : job_.result()} {}
    bool await_ready() const noexcept { return false; }
    bool await_suspend(std::coroutine_handle<> waiting) { return awaiter_.await_suspend(waiting); }
    R await_resume() {
        auto outcome = awaiter_.await_resume();
        if (!outcome) throw Stopped{};
        if constexpr (!std::is_void_v<R>) return std::move(*outcome);
    }

private:
    Job<R> job_;
    typename Job<R>::Awaiter awaiter_;
};
template <class F> Run<F> run_in_background(const Guard &guard, F work) { return {&guard, std::move(work)}; }
template <class F> Run<F> run_in_background(F work) { return {nullptr, std::move(work)}; }

} // namespace cute
