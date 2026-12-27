cmake_minimum_required(VERSION 3.21)
project(callbacks LANGUAGES CXX)
find_package(Cute REQUIRED)
find_package(Qt6 6.5 REQUIRED COMPONENTS Core)
qt_standard_project_setup()
enable_testing()
qt_add_executable(callbacks)
cute_target_sources(callbacks tasks.cute main.cute)
target_link_libraries(callbacks PRIVATE Qt6::Core)

# `cmake --build <dir> --target check` builds and runs the tests.
cute_add_test(callbacks TARGET callbacks FILES test/tasks_test.cute)
