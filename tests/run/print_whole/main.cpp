// Jobs print from their own threads: a line and its newline go out together,
// so two threads never share a line.
#include <cstdio>
#include <string>
#include <thread>
#include <vector>

#include <unistd.h>

#include "cute/runtime.h"

int main() {
    constexpr int threads = 8, lines = 20000;
    std::FILE *file = std::tmpfile();
    if (file == nullptr) return 2;
    std::fflush(stdout);
    const int real = dup(fileno(stdout));
    dup2(fileno(file), fileno(stdout));
    std::vector<std::thread> all;
    for (int t = 0; t < threads; ++t) {
        all.emplace_back([t] {
            const QString line(40, QChar(u'a' + t));
            for (int i = 0; i < lines; ++i) cute::print(line);
        });
    }
    for (std::thread &thread : all) thread.join();
    std::fflush(stdout);
    dup2(real, fileno(stdout));

    std::rewind(file);
    int whole = 0, broken = 0;
    char text[128];
    while (std::fgets(text, sizeof text, file) != nullptr) {
        const std::string line(text);
        const bool same = line.size() == 41 && line.find_first_not_of(line[0]) == 40 && line[40] == '\n';
        (same ? whole : broken)++;
    }
    std::printf("whole %d, broken %d\n", whole, broken);
}
