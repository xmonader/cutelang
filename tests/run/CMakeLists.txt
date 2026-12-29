# One executable per directory here; built by the examples superbuild. A
# directory holds Cute files, or one `main.cpp` that tests the runtime.
find_package(Cute REQUIRED)
find_package(Qt6 6.5 REQUIRED COMPONENTS Core Widgets Network Qml Quick Sql)
find_package(QCoro6 REQUIRED COMPONENTS Core Network)
qt_standard_project_setup(REQUIRES 6.5)
file(GLOB _dirs CONFIGURE_DEPENDS RELATIVE "${CMAKE_CURRENT_SOURCE_DIR}" "${CMAKE_CURRENT_SOURCE_DIR}/*")
foreach(_dir IN LISTS _dirs)
  file(GLOB _files CONFIGURE_DEPENDS "${CMAKE_CURRENT_SOURCE_DIR}/${_dir}/*.cute")
  if(EXISTS "${CMAKE_CURRENT_SOURCE_DIR}/${_dir}/CMakeLists.txt")
    # Several modules.
    add_subdirectory(${_dir})
  elseif(_files)
    qt_add_executable(run_${_dir})
    cute_target_sources(run_${_dir} ${_files})
    target_link_libraries(run_${_dir} PRIVATE Qt6::Core Qt6::Widgets Qt6::Network Qt6::Qml Qt6::Sql QCoro::Core)
  elseif(EXISTS "${CMAKE_CURRENT_SOURCE_DIR}/${_dir}/main.cpp")
    # The runtime header used from C++.
    add_executable(run_${_dir} ${_dir}/main.cpp)
    target_include_directories(run_${_dir} PRIVATE "${CUTE_RUNTIME_DIR}")
    target_link_libraries(run_${_dir} PRIVATE Qt6::Core Qt6::Widgets QCoro::Core)
    target_compile_features(run_${_dir} PRIVATE cxx_std_20)
  endif()
endforeach()

add_subdirectory("${CMAKE_CURRENT_SOURCE_DIR}/../cmake/qml_order" qml_order)
add_subdirectory("${CMAKE_CURRENT_SOURCE_DIR}/../qml" qml)
