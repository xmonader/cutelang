# The runtime of `background`, driven from C++. `scripts/test_background.sh`
# builds this twice, once with ThreadSanitizer.
cmake_minimum_required(VERSION 3.21)
project(background_runtime LANGUAGES CXX)
set(CMAKE_CXX_STANDARD 20)
set(CMAKE_CXX_STANDARD_REQUIRED ON)
list(APPEND CMAKE_MODULE_PATH "${CMAKE_CURRENT_SOURCE_DIR}/../../cmake/modules")
find_package(Qt6 6.5 REQUIRED COMPONENTS Core Network)
find_package(QCoro6 REQUIRED COMPONENTS Core)

foreach(program jobs stuck canary)
  add_executable(${program} ${program}.cpp)
  target_include_directories(${program} PRIVATE "${CMAKE_CURRENT_SOURCE_DIR}/../../runtime")
  target_link_libraries(${program} PRIVATE Qt6::Core QCoro::Core)
endforeach()
