cmake_minimum_required(VERSION 3.21)
project(gitview LANGUAGES CXX)

find_package(Cute REQUIRED)
find_package(Qt6 6.5 REQUIRED COMPONENTS Core Gui Widgets)
find_package(QCoro6 REQUIRED COMPONENTS Core)
qt_standard_project_setup()
enable_testing()

qt_add_executable(gitview)
cute_target_sources(gitview
    src/domain/bytes.cute
    src/domain/model.cute
    src/domain/status.cute
    src/domain/log.cute
    src/domain/graph.cute
    src/domain/diff.cute
    src/domain/patch.cute
    src/domain/blame.cute
    src/git/runner.cute
    src/git/commands.cute
    src/git/repository.cute
    src/app/session.cute
    src/ui/format.cute
    src/ui/history_model.cute
    src/ui/diff_view.cute
    src/ui/history_page.cute
    src/ui/changes_page.cute
    src/ui/refs_panel.cute
    src/ui/dialogs.cute
    src/ui/blame_window.cute
    src/ui/main_window.cute
    src/main.cute)
target_link_libraries(gitview PRIVATE Qt6::Core Qt6::Gui Qt6::Widgets QCoro::Core)

# `cmake --build <dir> --target check` builds and runs the tests.
cute_add_test(gitview TARGET gitview FILES
    test/parse_test.cute)
cute_add_test(gitview TARGET gitview HELPERS test/repos.cute FILES
    test/git_test.cute
    test/lines_test.cute
    test/session_test.cute
    test/window_test.cute
    test/select_test.cute
    test/remote_test.cute)
