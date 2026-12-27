add_library(multi_shared_deck SHARED)
cute_target_sources(multi_shared_deck MODULE Deck deck.cute)
target_link_libraries(multi_shared_deck PUBLIC Qt6::Widgets QCoro::Core)

qt_add_executable(run_multi_shared)
cute_target_sources(run_multi_shared main.cute USES multi_shared_deck)
set_target_properties(run_multi_shared PROPERTIES RUNTIME_OUTPUT_DIRECTORY "${CMAKE_CURRENT_BINARY_DIR}/..")
