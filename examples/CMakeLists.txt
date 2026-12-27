# Builds every example in one configure. Used by scripts/run_examples.sh; each
# example directory is also a complete project on its own.
cmake_minimum_required(VERSION 3.21)
project(cute_examples LANGUAGES CXX)
enable_testing()
file(GLOB _dirs CONFIGURE_DEPENDS RELATIVE "${CMAKE_CURRENT_SOURCE_DIR}" "${CMAKE_CURRENT_SOURCE_DIR}/[0-9]*")
foreach(_dir IN LISTS _dirs)
  if(EXISTS "${CMAKE_CURRENT_SOURCE_DIR}/${_dir}/CMakeLists.txt")
    add_subdirectory("${_dir}")
  endif()
endforeach()
add_subdirectory("${CMAKE_CURRENT_SOURCE_DIR}/../tests/run" tests_run)
