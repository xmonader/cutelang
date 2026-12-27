cmake_minimum_required(VERSION 3.21)
project(todo LANGUAGES CXX)
find_package(Cute REQUIRED)
find_package(Qt6 6.5 REQUIRED COMPONENTS Widgets)
qt_standard_project_setup()
enable_testing()
qt_add_executable(todo)
cute_target_sources(todo main.cute)
target_link_libraries(todo PRIVATE Qt6::Widgets)

# `cmake --build <dir> --target check` builds and runs the tests.
cute_add_test(todo TARGET todo FILES test/todo_test.cute)
