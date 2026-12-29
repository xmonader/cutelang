# Generated code called from C++, which can see whether a buffer was copied.
qt_add_executable(run_hidden_copies main.cpp)
cute_target_sources(run_hidden_copies probe.cute)
target_link_libraries(run_hidden_copies PRIVATE Qt6::Core)
set_target_properties(run_hidden_copies PROPERTIES RUNTIME_OUTPUT_DIRECTORY "${CMAKE_CURRENT_BINARY_DIR}/..")
