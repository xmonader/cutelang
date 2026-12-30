cmake_minimum_required(VERSION 3.21)
project(sqlview LANGUAGES CXX)

find_package(Cute REQUIRED)
find_package(Qt6 6.5 REQUIRED COMPONENTS Widgets Sql)
find_package(QCoro6 REQUIRED COMPONENTS Core)
# Qt's SQLite driver must use this same library, or Stop only works between rows.
find_package(SQLite3 REQUIRED)
qt_standard_project_setup()
enable_testing()
qt_add_executable(sqlview)
cute_target_sources(sqlview
    src/domain/value.cute
    src/domain/schema.cute
    src/domain/sqltext.cute
    src/domain/filter.cute
    src/domain/changes.cute
    src/domain/csv.cute
    src/storage/store.cute
    src/storage/jobs.cute
    src/storage/stop.cute
    src/storage/sqlite.cute
    src/storage/apply.cute
    src/storage/csvfiles.cute
    src/storage/history.cute
    src/ui/page_model.cute
    src/ui/result_model.cute
    src/ui/highlighter.cute
    src/ui/activity.cute
    src/ui/cell_dialog.cute
    src/ui/table_dialog.cute
    src/ui/import_dialog.cute
    src/ui/prompts.cute
    src/ui/filter_row.cute
    src/ui/data_page.cute
    src/ui/query_page.cute
    src/ui/main_window.cute
    src/main.cute)
# Registers with SQLite when the program starts and is called by nobody, so the
# linker is told to want it, in every program that links it.
add_library(sqlview_interrupt STATIC src/storage/interrupt.cpp)
target_compile_features(sqlview_interrupt PRIVATE cxx_std_20)
target_link_libraries(sqlview_interrupt PRIVATE SQLite::SQLite3)
target_link_options(sqlview_interrupt INTERFACE -Wl,-u,sqlview_interrupt)
target_link_libraries(sqlview PRIVATE Qt6::Widgets Qt6::Sql QCoro6::Core sqlview_interrupt)

# `cmake --build <dir> --target check` builds and runs the tests.
cute_add_test(sqlview TARGET sqlview HELPERS test/support.cute test/window_support.cute FILES
    test/domain_test.cute
    test/storage_test.cute
    test/window_test.cute
    test/background_test.cute
    test/safety_test.cute
    test/large_test.cute)
