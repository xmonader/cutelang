# Qt SQL, built apart from the other programs here because it needs the
# bindings that bindings/qt6/sql.cmake puts together.
find_package(Qt6 6.5 REQUIRED COMPONENTS Core Sql)
include("${CMAKE_CURRENT_SOURCE_DIR}/../../../bindings/qt6/sql.cmake")
qt_add_executable(run_sql)
cute_target_sources(run_sql main.cute)
target_link_libraries(run_sql PRIVATE Qt6::Core Qt6::Sql)
# Beside the other programs, where scripts/run_examples.sh looks.
set_target_properties(run_sql PROPERTIES RUNTIME_OUTPUT_DIRECTORY "${CMAKE_CURRENT_BINARY_DIR}/..")
