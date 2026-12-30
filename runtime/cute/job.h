// Which job the running thread works for. Apart from cute/background.h, so that
// a program without jobs can ask.
#pragma once

#include <atomic>
#include <cstdint>

#include "cute/runtime.h"

namespace cute::jobs {

/// The number of the job that runs on this thread, or 0 on any other thread.
CUTE_ONE_PER_PROCESS inline std::uint64_t &number() {
    static thread_local std::uint64_t value = 0;
    return value;
}

/// A number that no job has had.
CUTE_ONE_PER_PROCESS inline std::uint64_t next_number() {
    static std::atomic<std::uint64_t> last{0};
    return ++last;
}

} // namespace cute::jobs
