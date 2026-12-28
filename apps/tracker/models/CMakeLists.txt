# The domain: no widgets, no files, no network.
add_library(tracker_models ${TRACKER_LIBRARY_TYPE})
cute_target_sources(tracker_models MODULE Models
    task.cute
    graph.cute
    changes.cute
    session.cute
    query.cute
    stats.cute)
target_link_libraries(tracker_models PUBLIC Qt6::Core)

cute_add_test(models TARGET tracker_models HELPERS ../test/fakes.cute FILES
    ../test/models_test.cute
    ../test/query_test.cute)
