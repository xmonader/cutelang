cmake_minimum_required(VERSION 3.21)
project(sqlview LANGUAGES CXX)

find_package(Cute REQUIRED)
find_package(Qt6 6.5 REQUIRED COMPONENTS Widgets Sql)
qt_standard_project_setup()
enable_testing()
# Qt SQL for Cute; see the file for why this is not an `import`.
include("${CUTE_BINDINGS_DIR}/sql.cmake")

qt_add_executable(sqlview)
cute_target_sources(sqlview
    src/domain/value.cute
    src/domain/schema.cute
    src/domain/sqltext.cute
    src/domain/filter.cute
    src/domain/changes.cute
    src/domain/csv.cute
    src/storage/store.cute
    src/storage/sqlite.cute
    src/storage/apply.cute
    src/storage/csvfiles.cute
    src/storage/history.cute
    src/ui/page_model.cute
    src/ui/result_model.cute
    src/ui/highlighter.cute
    src/ui/cell_dialog.cute
    src/ui/table_dialog.cute
    src/ui/import_dialog.cute
    src/ui/prompts.cute
    src/ui/filter_row.cute
    src/ui/data_page.cute
    src/ui/query_page.cute
    src/ui/main_window.cute
    src/main.cute)
target_link_libraries(sqlview PRIVATE Qt6::Widgets Qt6::Sql)

# `cmake --build <dir> --target check` builds and runs the tests.
cute_add_test(sqlview TARGET sqlview HELPERS test/support.cute test/window_support.cute FILES
    test/domain_test.cute
    test/storage_test.cute
    test/window_test.cute
    test/safety_test.cute
    test/large_test.cute)
