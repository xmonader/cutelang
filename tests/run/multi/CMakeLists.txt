# Three modules: `app` uses `store`, which uses `models`.
add_library(multi_models STATIC)
cute_target_sources(multi_models MODULE Models models/item.cute models/node.cute)
target_link_libraries(multi_models PUBLIC Qt6::Core QCoro::Core)

add_library(multi_store STATIC)
cute_target_sources(multi_store MODULE Store store/shop.cute USES multi_models)

qt_add_executable(run_multi)
cute_target_sources(run_multi app/main.cute USES multi_models multi_store)
target_link_libraries(run_multi PRIVATE Qt6::Core)
set_target_properties(run_multi PROPERTIES RUNTIME_OUTPUT_DIRECTORY "${CMAKE_CURRENT_BINARY_DIR}/..")
