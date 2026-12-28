# The runtime of `background`, driven from C++, and a Cute program that starts
# jobs. `scripts/test_background.sh` builds this twice, once with
# ThreadSanitizer.
cmake_minimum_required(VERSION 3.21)
project(background_runtime LANGUAGES CXX)
set(CMAKE_CXX_STANDARD 20)
set(CMAKE_CXX_STANDARD_REQUIRED ON)
list(APPEND CMAKE_MODULE_PATH "${CMAKE_CURRENT_SOURCE_DIR}/../../cmake/modules")
find_package(Qt6 6.5 REQUIRED COMPONENTS Core Gui Network Test)
find_package(QCoro6 REQUIRED COMPONENTS Core)

foreach(program jobs stuck canary)
  add_executable(${program} ${program}.cpp)
  target_include_directories(${program} PRIVATE "${CMAKE_CURRENT_SOURCE_DIR}/../../runtime")
  target_link_libraries(${program} PRIVATE Qt6::Core QCoro::Core)
endforeach()

# What the language lets into a job, run as the compiler wrote it.
find_package(Cute REQUIRED)
qt_standard_project_setup(REQUIRES 6.5)
foreach(program jobs objects handles streams dispatch)
  qt_add_executable(cute_${program})
  cute_target_sources(cute_${program} "${CMAKE_CURRENT_SOURCE_DIR}/../run/background_${program}/main.cute")
  target_link_libraries(cute_${program} PRIVATE Qt6::Core Qt6::Gui QCoro::Core)
endforeach()

# Programs whose job ignores cancel: the exit code must be their own.
foreach(program exit_async exit_plain)
  qt_add_executable(${program})
  cute_target_sources(${program} "${CMAKE_CURRENT_SOURCE_DIR}/${program}/main.cute")
  target_link_libraries(${program} PRIVATE Qt6::Core QCoro::Core)
endforeach()

enable_testing()
cute_add_test(background_jobs TARGET cute_handles FILES jobs_test.cute)

# A job that runs what a library promises.
add_library(models STATIC)
cute_target_sources(models MODULE Models library/library.cute)
target_link_libraries(models PUBLIC Qt6::Core QCoro::Core)
qt_add_executable(cute_library)
cute_target_sources(cute_library library/main.cute USES models)
