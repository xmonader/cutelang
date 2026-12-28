cmake_minimum_required(VERSION 3.21)
project(logview LANGUAGES CXX)

find_package(Cute REQUIRED)
find_package(Qt6 6.5 REQUIRED COMPONENTS Widgets)
find_package(QCoro6 REQUIRED COMPONENTS Core)
qt_standard_project_setup()
enable_testing()

qt_add_executable(logview)
cute_target_sources(logview
    src/domain/format.cute
    src/domain/reader.cute
    src/domain/marks.cute
    src/domain/histogram.cute
    src/domain/indexing.cute
    src/domain/query.cute
    src/domain/scanning.cute
    src/domain/paging.cute
    src/domain/follow.cute
    src/domain/document.cute
    src/domain/scan.cute
    src/ui/rows.cute
    src/ui/line_view.cute
    src/storage/settings.cute
    src/ui/prompts.cute
    src/ui/histogram_view.cute
    src/ui/tab.cute
    src/ui/window.cute
    src/main.cute)
target_link_libraries(logview PRIVATE Qt6::Widgets QCoro::Core)

# `cmake --build <dir> --target check` builds and runs the tests.
cute_add_test(logview TARGET logview HELPERS test/support.cute test/fakes.cute FILES
    test/index_test.cute
    test/jobs_test.cute
    test/follow_test.cute
    test/window_test.cute
    test/format_test.cute
    test/review_test.cute)
