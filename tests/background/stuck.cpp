// A job that never looks whether it was cancelled cannot keep the program from
// ending: two seconds after the end it is given up, and the program ends with
// its own exit code.
#include <cstdio>

#include <QtCore/QThread>

#include "cute/background.h"

int main(int argc, char **argv) {
    QCoreApplication app(argc, argv);
    static std::atomic<bool> started{false};
    const auto job = cute::background([] {
        started = true;
        for (;;) QThread::msleep(10);
    });
    while (!started) QThread::msleep(1);
    cute::jobs::set_exit_code(7);
    std::printf("leaving\n");
    return 7;
}
