# Projects in JSON files and behind HTTP.
add_library(tracker_storage ${TRACKER_LIBRARY_TYPE})
cute_target_sources(tracker_storage MODULE Storage
    store.cute
    codec.cute
    files.cute
    http.cute
    USES tracker_models)
target_link_libraries(tracker_storage PUBLIC Qt6::Core Qt6::Network QCoro::Core QCoro::Network)

cute_add_test(storage TARGET tracker_storage HELPERS ../test/fakes.cute FILES ../test/storage_test.cute)
