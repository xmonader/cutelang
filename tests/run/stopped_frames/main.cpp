// An `async fn` whose object was deleted while it waited stops for good. Its
// frame and the frames of those that await it are freed all the same, and no
// code after a wait runs.
#include <cstdio>

#include "cute/async.h"

static int made = 0, gone = 0, went_on = 0;
struct Held {
    Held() { ++made; }
    ~Held() { ++gone; }
};

static QCoro::Task<void> inner(QObject *self) {
    const cute::Guard cute_guard{self};
    Held held;
    co_await cute::sleep(0);
    co_await cute_guard.alive();
    ++went_on;
}
static QCoro::Task<void> outer(QObject *self) {
    Held held;
    co_await inner(self);
    ++went_on;
}

int main(int argc, char **argv) {
    QCoreApplication app(argc, argv);
    for (int i = 0; i < 1000; ++i) {
        auto *object = new QObject;
        outer(object);
        delete object;
    }
    QEventLoop loop;
    QTimer::singleShot(100, &loop, &QEventLoop::quit);
    loop.exec();
    std::printf("locals made %d, destroyed %d, went on %d\n", made, gone, went_on);
}
