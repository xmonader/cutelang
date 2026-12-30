// Stopping a statement that runs on another thread. QSQLITE does not support
// QSqlDriver::cancelQuery, and a Cute program cannot call C++ of its own, so
// this registers with SQLite itself and the Cute code speaks to it in SQL.
// Every connection that the program opens through the system's SQLite gets
// these functions, which views and triggers cannot call:
//
//   sqlview_watch(token, busy)  let `sqlview_stop(token)` interrupt this
//                               connection, and wait `busy` ms for a lock
//   sqlview_stop(token)         ask the watched work to stop, from any thread
//   sqlview_forget(token)       the work has ended
//   sqlview_stopped()           whether this connection was asked to stop
//   sqlview_in_transaction()    whether a transaction is open here
//
// Cancelling a Cute job is not seen here, only `sqlview_stop`: the window asks
// for that before it closes.

#include <sqlite3.h>

#include <atomic>
#include <chrono>
#include <mutex>
#include <set>
#include <thread>

namespace {

std::mutex lock;
std::set<sqlite3_int64> stops;
// Counts the requests, so that a connection looks into `stops` only after one.
std::atomic<unsigned> requests{0};

struct Watch {
    sqlite3_int64 token = 0;
    int busyWait = 0;
    std::chrono::steady_clock::time_point lockedSince;
    unsigned seen = 0;
    bool stopped = false;
};

bool halted(Watch *watch) {
    const unsigned now = requests.load(std::memory_order_acquire);
    if (now != watch->seen) {
        const std::lock_guard<std::mutex> held(lock);
        watch->seen = now;
        watch->stopped = stops.count(watch->token) != 0;
    }
    return watch->stopped;
}

int progress(void *watch) { return halted(static_cast<Watch *>(watch)) ? 1 : 0; }

// SQLite's own busy handler sleeps without looking at anything.
int busy(void *data, int tries) {
    auto *watch = static_cast<Watch *>(data);
    const auto now = std::chrono::steady_clock::now();
    if (tries == 0) watch->lockedSince = now;
    if (halted(watch) || now - watch->lockedSince >= std::chrono::milliseconds(watch->busyWait)) return 0;
    std::this_thread::sleep_for(std::chrono::milliseconds(10));
    return 1;
}

Watch *watchOf(sqlite3_context *context) { return static_cast<Watch *>(sqlite3_user_data(context)); }

void watch(sqlite3_context *context, int, sqlite3_value **values) {
    Watch *of = watchOf(context);
    of->token = sqlite3_value_int64(values[0]);
    of->seen = 0;
    of->stopped = false;
    of->busyWait = sqlite3_value_int(values[1]);
    sqlite3 *db = sqlite3_context_db_handle(context);
    // Called every 10000 instructions of the virtual machine, well under a
    // millisecond apart, and costs one load when nothing asked to stop.
    sqlite3_progress_handler(db, 10000, progress, of);
    sqlite3_busy_handler(db, busy, of);
    sqlite3_result_int(context, 1);
}

void stop(sqlite3_context *context, int, sqlite3_value **values) {
    const std::lock_guard<std::mutex> held(lock);
    stops.insert(sqlite3_value_int64(values[0]));
    requests.fetch_add(1, std::memory_order_release);
    sqlite3_result_int(context, 1);
}

void forget(sqlite3_context *context, int, sqlite3_value **values) {
    const std::lock_guard<std::mutex> held(lock);
    stops.erase(sqlite3_value_int64(values[0]));
    sqlite3_result_int(context, 1);
}

void stopped(sqlite3_context *context, int, sqlite3_value **) {
    sqlite3_result_int(context, halted(watchOf(context)) ? 1 : 0);
}

void inTransaction(sqlite3_context *context, int, sqlite3_value **) {
    sqlite3_result_int(context, sqlite3_get_autocommit(sqlite3_context_db_handle(context)) ? 0 : 1);
}

int extend(sqlite3 *db, char **, const sqlite3_api_routines *) {
    auto *of = new Watch;
    constexpr int flags = SQLITE_UTF8 | SQLITE_DIRECTONLY;
    // The first function owns `of`: SQLite deletes it with the connection, and
    // also when registering fails.
    int result = sqlite3_create_function_v2(db, "sqlview_watch", 2, flags, of, watch, nullptr, nullptr,
        [](void *data) { delete static_cast<Watch *>(data); });
    const struct {
        const char *name;
        int arguments;
        void (*call)(sqlite3_context *, int, sqlite3_value **);
    } others[] = {{"sqlview_stop", 1, stop}, {"sqlview_forget", 1, forget}, {"sqlview_stopped", 0, stopped},
        {"sqlview_in_transaction", 0, inTransaction}};
    for (const auto &other : others) {
        if (result == SQLITE_OK) {
            result = sqlite3_create_function_v2(db, other.name, other.arguments, flags, of, other.call, nullptr, nullptr, nullptr);
        }
    }
    return result;
}

} // namespace

// Named in CMakeLists.txt, which makes the linker keep this file.
extern "C" const int sqlview_interrupt = sqlite3_auto_extension(reinterpret_cast<void (*)()>(extend));
