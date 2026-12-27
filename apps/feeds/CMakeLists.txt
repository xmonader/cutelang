cmake_minimum_required(VERSION 3.21)
project(feeds LANGUAGES CXX)
find_package(Cute REQUIRED)
find_package(Qt6 6.5 REQUIRED COMPONENTS Core Gui Widgets Network)
find_package(QCoro6 REQUIRED COMPONENTS Core Network)
qt_standard_project_setup()
enable_testing()
qt_add_executable(feeds)
cute_target_sources(feeds
    src/model.cute
    src/dates.cute
    src/xmltext.cute
    src/feedparser.cute
    src/opml.cute
    src/storage.cute
    src/http.cute
    src/refresher.cute
    src/downloads.cute
    src/session.cute
    src/feedtree.cute
    src/settingsdialog.cute
    src/mainwindow.cute
    src/articleview.cute
    src/downloadpanel.cute
    src/main.cute)
target_link_libraries(feeds PRIVATE Qt6::Core Qt6::Gui Qt6::Widgets Qt6::Network QCoro::Core QCoro::Network)

# `cmake --build <dir> --target check` builds and runs the tests. The HTTP test
# server is compiled into the tests that need it: cute_add_test takes one file
# per test program, so the shared file is added to the list of sources first.
cute_add_test(feeds TARGET feeds FILES test/domain_test.cute test/storage_test.cute)
set_property(TARGET feeds APPEND PROPERTY CUTE_SOURCES "${CMAKE_CURRENT_SOURCE_DIR}/test/server.cute")
cute_add_test(feeds TARGET feeds FILES test/network_test.cute test/window_test.cute)
