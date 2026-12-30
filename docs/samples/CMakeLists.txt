# Every sample of docs/TUTORIAL.md and docs/GUIDE.md, built in one configure by
# scripts/check_docs.sh. A `NAME.cute` with a `NAME.out` is a program. A
# `NAME_test.cute` is a test file of the program `NAME`. A `NAME.cute` with only a
# `NAME.err` must fail to compile; the checker runs `cutec check` on it instead.
cmake_minimum_required(VERSION 3.21)
project(cute_doc_samples LANGUAGES CXX)
find_package(Cute REQUIRED)
find_package(Qt6 6.5 REQUIRED COMPONENTS Core Gui Widgets Network Qml Quick Sql)
find_package(QCoro6 REQUIRED COMPONENTS Core Network)
qt_standard_project_setup(REQUIRES 6.5)
enable_testing()

file(GLOB _sources CONFIGURE_DEPENDS "${CMAKE_CURRENT_SOURCE_DIR}/*.cute")
set(_tests "")
foreach(_src IN LISTS _sources)
  get_filename_component(_name "${_src}" NAME_WE)
  if(_name MATCHES "_test$")
    list(APPEND _tests "${_src}")
  elseif(EXISTS "${CMAKE_CURRENT_SOURCE_DIR}/${_name}.out" OR NOT EXISTS "${CMAKE_CURRENT_SOURCE_DIR}/${_name}.err")
    qt_add_executable(sample_${_name})
    cute_target_sources(sample_${_name} "${_src}")
    target_link_libraries(sample_${_name} PRIVATE Qt6::Core Qt6::Gui Qt6::Widgets Qt6::Network
      Qt6::Qml Qt6::Quick Qt6::Sql QCoro::Core)
  endif()
endforeach()

foreach(_src IN LISTS _tests)
  get_filename_component(_name "${_src}" NAME_WE)
  string(REGEX REPLACE "_test$" "" _base "${_name}")
  cute_add_test(sample_${_base} TARGET sample_${_base} FILES "${_src}")
endforeach()
