cmake_minimum_required(VERSION 3.21)
project(injection LANGUAGES CXX)
find_package(Cute REQUIRED)
find_package(Qt6 6.5 REQUIRED COMPONENTS Core)
qt_standard_project_setup()
enable_testing()
qt_add_executable(injection)
cute_target_sources(injection main.cute)
target_link_libraries(injection PRIVATE Qt6::Core)

# `cmake --build <dir> --target check` builds and runs the tests.
cute_add_test(injection TARGET injection FILES test/journal_test.cute)
