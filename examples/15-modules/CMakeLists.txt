cmake_minimum_required(VERSION 3.21)
project(shop_modules LANGUAGES CXX)
find_package(Cute REQUIRED)
find_package(Qt6 6.5 REQUIRED COMPONENTS Core)
qt_standard_project_setup(REQUIRES 6.5)
enable_testing()

# A library with a module name, which is also its C++ namespace.
add_library(catalog STATIC)
cute_target_sources(catalog MODULE Catalog catalog/catalog.cute)
target_link_libraries(catalog PUBLIC Qt6::Core)

# `USES` lets these files `import Catalog`, and links it.
add_library(checkout STATIC)
cute_target_sources(checkout MODULE Checkout checkout/basket.cute USES catalog)

qt_add_executable(modules)
cute_target_sources(modules main.cute USES catalog checkout)

cute_add_test(catalog TARGET catalog FILES test/catalog_test.cute)
cute_add_test(checkout TARGET checkout FILES test/basket_test.cute)
cute_add_test(app TARGET modules FILES test/app_test.cute)
