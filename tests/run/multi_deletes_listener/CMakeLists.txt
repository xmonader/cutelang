# The program of multi_deletes with another argument.
qt_add_executable(run_multi_deletes_listener)
cute_target_sources(run_multi_deletes_listener ../multi_deletes/main.cute USES multi_deletes_nodes)
set_target_properties(run_multi_deletes_listener PROPERTIES RUNTIME_OUTPUT_DIRECTORY "${CMAKE_CURRENT_BINARY_DIR}/..")
