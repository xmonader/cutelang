# The server is a library so that the tests can run it in their own process.
add_library(tracker_server_lib ${TRACKER_LIBRARY_TYPE})
cute_target_sources(tracker_server_lib MODULE Server server.cute USES tracker_models tracker_storage)

qt_add_executable(tracker-server)
cute_target_sources(tracker-server main.cute USES tracker_models tracker_storage tracker_server_lib)

# The client and the server are tested together, over real sockets.
cute_add_test(http TARGET tracker_server_lib HELPERS ../test/fakes.cute ../test/netfakes.cute
    FILES ../test/server_test.cute)
