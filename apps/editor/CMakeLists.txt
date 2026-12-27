cmake_minimum_required(VERSION 3.21)
project(cute_editor LANGUAGES CXX)
find_package(Cute REQUIRED)
find_package(Qt6 6.5 REQUIRED COMPONENTS Core)
qt_standard_project_setup()
enable_testing()
qt_add_executable(cute-editor)
cute_target_sources(cute-editor
  domain/textformat.cute domain/search.cute domain/syntax.cute domain/filesystem.cute
  domain/findfiles.cute domain/document.cute store/settings.cute store/state.cute
  main.cute)
target_link_libraries(cute-editor PRIVATE Qt6::Core)

# `cmake --build <dir> --target check` builds and runs the tests.
cute_add_test(editor TARGET cute-editor FILES
  test/text_test.cute test/syntax_test.cute test/store_test.cute)
