// Two races made on purpose. ThreadSanitizer must report both, or its silence
// about the rest means nothing.
#include <cstdio>
#include <cstring>

#include <QtCore/QByteArray>
#include <QtCore/QEventLoop>

#include "cute/background.h"

static int plain = 0;

static QCoro::Task<void> race_plain() {
    const auto job = cute::background([] {
        for (int i = 0; i < 100000; ++i) ++plain;
    });
    for (int i = 0; i < 100000; ++i) ++plain;
    co_await job.result();
    std::printf("%d\n", plain > 0);
}

// The job writes through a pointer into the buffer that the list on the main
// thread shares.
static QCoro::Task<void> race_buffer() {
    QByteArray shared(1000, 'a');
    char *const bytes = shared.data();
    const auto job = cute::background([bytes] {
        for (int i = 0; i < 1000; ++i) bytes[i] = 'b';
    });
    int b = 0;
    // In code of the program: the sanitizer sees nothing that Qt's libraries do.
    for (int round = 0; round < 100; ++round) {
        for (const char c : std::as_const(shared)) b += c == 'b';
    }
    co_await job.result();
    std::printf("%d\n", b >= 0);
}

int main(int argc, char **argv) {
    QCoreApplication app(argc, argv);
    const bool buffer = argc > 1 && std::strcmp(argv[1], "buffer") == 0;
    QEventLoop loop;
    auto run = [&loop, buffer]() -> QCoro::Task<void> {
        if (buffer) {
            co_await race_buffer();
        } else {
            co_await race_plain();
        }
        loop.quit();
    };
    const auto task = run();
    loop.exec();
}
