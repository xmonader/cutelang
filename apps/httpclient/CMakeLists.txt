cmake_minimum_required(VERSION 3.21)
project(httpclient LANGUAGES CXX)

find_package(Cute REQUIRED)
find_package(Qt6 6.5 REQUIRED COMPONENTS Widgets Network)
find_package(QCoro6 REQUIRED COMPONENTS Core)
qt_standard_project_setup()
enable_testing()

qt_add_executable(httpclient)
cute_target_sources(httpclient
    src/domain/request.cute
    src/domain/variables.cute
    src/domain/codec.cute
    src/domain/redact.cute
    src/domain/prepare.cute
    src/domain/curl.cute
    src/domain/json.cute
    src/domain/body.cute
    src/domain/checks.cute
    src/net/exchange.cute
    src/storage/files.cute
    src/storage/workspace.cute
    src/storage/private.cute
    src/main.cute)
target_link_libraries(httpclient PRIVATE Qt6::Widgets Qt6::Network QCoro::Core)

# `cmake --build <dir> --target check` builds and runs the tests.
cute_add_test(httpclient TARGET httpclient HELPERS test/server.cute FILES
    test/domain_test.cute
    test/network_test.cute
    test/storage_test.cute)
