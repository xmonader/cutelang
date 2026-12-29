# A project whose tests are partly meant to fail; scripts/test_testing.sh builds
# it and compares what CTest says with expected.txt.
cmake_minimum_required(VERSION 3.21)
project(cute_testing LANGUAGES CXX)
find_package(Cute REQUIRED)
find_package(Qt6 6.5 REQUIRED COMPONENTS Core Widgets)
qt_standard_project_setup(REQUIRES 6.5)
enable_testing()

qt_add_executable(shop)
cute_target_sources(shop app.cute)
target_link_libraries(shop PRIVATE Qt6::Widgets)

cute_add_test(shop TARGET shop FILES basics_test.cute setup_test.cute repr_test.cute async_test.cute stops_test.cute result_test.cute deleted_test.cute generic_test.cute self_deleted_test.cute argument_deletes_test.cute dropped_items_test.cute client_test.cute mouse_test.cute)
cute_add_test(shop_stock TARGET shop HELPERS stock.cute FILES price_test.cute scale_test.cute)
add_subdirectory(qml)
add_subdirectory(lib)
add_subdirectory(shared)
add_subdirectory(foreign)
add_subdirectory(uses)
