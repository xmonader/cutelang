// The record of who uses what does not grow while one device is used by many
// short-lived users, with and without QObject.
#include <QtCore/QBuffer>
#include <QtCore/QCoreApplication>
#include <QtCore/QTextStream>
#include <cute/runtime.h>

#include <cstdio>

int main(int argc, char **argv) {
    QCoreApplication app(argc, argv);
    cute::Owned<QBuffer> device = cute::own(new QBuffer);
    for (int i = 0; i < 10000; ++i) {
        auto stream = cute::own(static_cast<QTextStream *>(new cute::tracked_t<QTextStream>()));
        cute::uses(stream.get(), device.get());
        QObject user;
        cute::uses(&user, device.get());
    }
    std::printf("after 20000 users: %zu\n", cute::Uses::instance().size());
}
