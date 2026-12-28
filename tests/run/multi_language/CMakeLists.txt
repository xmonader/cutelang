# Constants, `as?`, const Qt overrides and the string forms across modules;
# `Models` is a shared library.
add_library(multi_language_models SHARED)
cute_target_sources(multi_language_models MODULE Models models.cute limits.cute)
target_link_libraries(multi_language_models PUBLIC Qt6::Core)

add_library(multi_language_other STATIC)
cute_target_sources(multi_language_other MODULE Other other.cute)
target_link_libraries(multi_language_other PUBLIC Qt6::Core)

qt_add_executable(run_multi_language)
cute_target_sources(run_multi_language main.cute USES multi_language_models multi_language_other)
set_target_properties(run_multi_language PROPERTIES RUNTIME_OUTPUT_DIRECTORY "${CMAKE_CURRENT_BINARY_DIR}/..")
