cmake_minimum_required(VERSION 3.21)
project(diagram LANGUAGES CXX)

find_package(Cute REQUIRED)
find_package(Qt6 6.5 REQUIRED COMPONENTS Widgets)
qt_standard_project_setup()
enable_testing()

qt_add_executable(diagram)
cute_target_sources(diagram
    src/domain/model.cute
    src/domain/edit.cute
    src/domain/geometry.cute
    src/domain/routing.cute
    src/domain/snapping.cute
    src/domain/json.cute
    src/domain/editor.cute
    src/domain/svg.cute
    src/store/storage.cute
    src/store/recovery.cute
    src/store/recents.cute
    src/ui/mirror.cute
    src/ui/export.cute
    src/ui/label_editor.cute
    src/ui/canvas.cute
    src/ui/prompts.cute
    src/ui/style_panel.cute
    src/ui/window.cute
    src/ui/application.cute
    src/main.cute)
target_link_libraries(diagram PRIVATE Qt6::Widgets)

# `cmake --build <dir> --target check` builds and runs the tests.
cute_add_test(diagram TARGET diagram FILES
    test/domain_test.cute
    test/storage_test.cute)
cute_add_test(diagram TARGET diagram HELPERS test/rig.cute FILES
    test/window_test.cute
    test/rotate_test.cute
    test/large_test.cute)
