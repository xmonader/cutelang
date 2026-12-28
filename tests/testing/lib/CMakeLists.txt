# Tests of a library with a module name and `@qml` types, and of an executable
# that uses it. Both load QML and share helper files among two test files.
find_package(Qt6 6.5 REQUIRED COMPONENTS Quick)

add_library(counters STATIC)
cute_target_sources(counters MODULE Counters counter.cute)
qt_add_qml_module(counters URI Counters VERSION 1.0 QML_FILES Tally.qml
  OUTPUT_DIRECTORY "${CMAKE_BINARY_DIR}/qml/Counters")
target_link_libraries(counters PUBLIC Qt6::Quick)

qt_add_executable(board)
cute_target_sources(board board.cute USES counters)
qt_add_qml_module(board URI Board VERSION 1.0 QML_FILES Board.qml)
target_link_libraries(board PRIVATE Qt6::Quick)

cute_add_test(counters TARGET counters HELPERS test/steps.cute
  FILES test/counter_test.cute test/private_test.cute)
cute_add_test(board TARGET board HELPERS test/hooks.cute
  FILES test/board_test.cute test/deletion_test.cute)
