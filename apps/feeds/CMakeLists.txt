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
    src/main.cute)
target_link_libraries(feeds PRIVATE Qt6::Core Qt6::Gui Qt6::Widgets Qt6::Network QCoro::Core QCoro::Network)

cute_add_test(feeds TARGET feeds FILES test/domain_test.cute)
