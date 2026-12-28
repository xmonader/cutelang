# Each file of `app` names declarations of another module that nothing else in
# it names: its header has to include, or declare, each of them by itself.
add_library(multi_names_shelf STATIC)
cute_target_sources(multi_names_shelf MODULE Shelf
  shelf/store.cute shelf/point.cute shelf/color.cute shelf/box.cute)
target_link_libraries(multi_names_shelf PUBLIC Qt6::Core QCoro::Core)

qt_add_executable(run_multi_names)
cute_target_sources(run_multi_names
  app/main.cute app/returns.cute app/params.cute app/fields.cute app/signals.cute app/functions.cute
  app/lists.cute app/cases.cute app/generics.cute app/values.cute
  USES multi_names_shelf)
target_link_libraries(run_multi_names PRIVATE Qt6::Core QCoro::Core)
set_target_properties(run_multi_names PROPERTIES RUNTIME_OUTPUT_DIRECTORY "${CMAKE_CURRENT_BINARY_DIR}/..")
