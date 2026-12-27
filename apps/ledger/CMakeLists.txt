cmake_minimum_required(VERSION 3.21)
project(ledger LANGUAGES CXX)

find_package(Cute REQUIRED)
find_package(Qt6 6.5 REQUIRED COMPONENTS Widgets)
qt_standard_project_setup()
enable_testing()

qt_add_executable(ledger)
cute_target_sources(ledger
    src/domain/money.cute
    src/domain/model.cute
    src/domain/ledger.cute
    src/domain/commands.cute
    src/domain/history.cute
    src/domain/recurring.cute
    src/domain/report.cute
    src/domain/csv.cute
    src/domain/importing.cute
    src/domain/json.cute
    src/domain/storage.cute
    src/domain/session.cute
    src/ui/format.cute
    src/ui/prompts.cute
    src/ui/table_model.cute
    src/ui/proxy.cute
    src/ui/delegate.cute
    src/ui/entry_dialog.cute
    src/ui/account_dialog.cute
    src/ui/import_dialog.cute
    src/ui/budget_page.cute
    src/ui/charts.cute
    src/ui/report_page.cute
    src/ui/recurring_page.cute
    src/ui/transaction_page.cute
    src/ui/main_window.cute
    src/main.cute)
target_link_libraries(ledger PRIVATE Qt6::Widgets)

# `cmake --build <dir> --target check` builds and runs the tests.
cute_add_test(ledger TARGET ledger FILES
    test/domain_test.cute
    test/storage_test.cute
    test/window_test.cute
    test/large_test.cute)
