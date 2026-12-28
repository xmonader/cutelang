# The program of multi_deletes with another argument.
qt_add_executable(run_multi_deletes_call)
cute_target_sources(run_multi_deletes_call ../multi_deletes/main.cute USES multi_deletes_nodes)
set_target_properties(run_multi_deletes_call PROPERTIES RUNTIME_OUTPUT_DIRECTORY "${CMAKE_CURRENT_BINARY_DIR}/..")
