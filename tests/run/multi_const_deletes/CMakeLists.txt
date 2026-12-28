# `data()` of a library's model runs a method the application replaces, which
# deletes the model.
add_library(multi_const_deletes_models STATIC)
cute_target_sources(multi_const_deletes_models MODULE Models models.cute)
target_link_libraries(multi_const_deletes_models PUBLIC Qt6::Core)

qt_add_executable(run_multi_const_deletes)
cute_target_sources(run_multi_const_deletes main.cute USES multi_const_deletes_models)
set_target_properties(run_multi_const_deletes PROPERTIES RUNTIME_OUTPUT_DIRECTORY "${CMAKE_CURRENT_BINARY_DIR}/..")
