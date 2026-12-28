add_library(multi_deletes_nodes STATIC)
cute_target_sources(multi_deletes_nodes MODULE Nodes nodes.cute)
target_link_libraries(multi_deletes_nodes PUBLIC Qt6::Core)

qt_add_executable(run_multi_deletes)
cute_target_sources(run_multi_deletes main.cute USES multi_deletes_nodes)
set_target_properties(run_multi_deletes PROPERTIES RUNTIME_OUTPUT_DIRECTORY "${CMAKE_CURRENT_BINARY_DIR}/..")
