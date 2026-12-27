# `cute_add_test`, included by CuteConfig.cmake.
#
# The sources of the tested executable are compiled once, without `fn main`,
# into the library `<target>_testlib`. Each test executable adds its own file and
# the helper files, and links that library. For a `qt_add_qml_module` target the
# library is a QML module of the same URI with the same files.

# The `.cute.h` and `.cute.cpp` that cutec writes for each file.
function(_cute_generated out dir)
  set(_generated)
  foreach(_source IN LISTS ARGN)
    _cute_stem(_stem "${_source}")
    list(APPEND _generated "${dir}/${_stem}.cute.h" "${dir}/${_stem}.cute.cpp")
  endforeach()
  set(${out} "${_generated}" PARENT_SCOPE)
endfunction()

# Gives `lib` the QML module of `target`.
function(_cute_test_qml_module lib target)
  foreach(_property URI VERSION RESOURCE_PREFIX QML_FILES RESOURCES IMPORTS DEPENDENCIES)
    get_target_property(_${_property} ${target} QT_QML_MODULE_${_property})
    if(NOT _${_property})
      set(_${_property} "")
    endif()
  endforeach()
  get_target_property(_dir ${target} SOURCE_DIR)

  # A path relative to the target's directory is also the name of the file in
  # the module. This directory may be another one, so say both.
  foreach(_list QML_FILES RESOURCES)
    set(_absolute)
    foreach(_file IN LISTS _${_list})
      get_filename_component(_abs "${_file}" ABSOLUTE BASE_DIR "${_dir}")
      foreach(_property QT_RESOURCE_ALIAS QT_QML_SINGLETON_TYPE QT_QML_INTERNAL_TYPE
          QT_QML_SOURCE_VERSIONS QT_QML_SOURCE_TYPENAME)
        get_source_file_property(_value "${_abs}" TARGET_DIRECTORY ${target} ${_property})
        if(NOT _value STREQUAL "NOTFOUND")
          set_source_files_properties("${_abs}" PROPERTIES ${_property} "${_value}")
        elseif(_property STREQUAL "QT_RESOURCE_ALIAS")
          file(RELATIVE_PATH _alias "${_dir}" "${_abs}")
          set_source_files_properties("${_abs}" PROPERTIES QT_RESOURCE_ALIAS "${_alias}")
        endif()
      endforeach()
      list(APPEND _absolute "${_abs}")
    endforeach()
    set(_${_list} "${_absolute}")
  endforeach()

  string(REPLACE "." "/" _path "${_URI}")
  set(_optional)
  foreach(_property QML_FILES RESOURCES IMPORTS DEPENDENCIES)
    if(_${_property})
      list(APPEND _optional ${_property} ${_${_property}})
    endif()
  endforeach()
  # The property holds the whole prefix, ending in the module's path, which
  # qt_add_qml_module appends again.
  if(_RESOURCE_PREFIX)
    string(REGEX REPLACE "/${_path}/?$" "" _RESOURCE_PREFIX "${_RESOURCE_PREFIX}")
    if(NOT _RESOURCE_PREFIX)
      set(_RESOURCE_PREFIX "/")
    endif()
    list(APPEND _optional RESOURCE_PREFIX "${_RESOURCE_PREFIX}")
  endif()
  qt_add_qml_module(${lib}
    URI ${_URI}
    VERSION ${_VERSION}
    NO_PLUGIN
    OUTPUT_DIRECTORY "${CMAKE_CURRENT_BINARY_DIR}/cute_gen/${lib}/qml/${_path}"
    ${_optional})
  # Qt writes a file for its language server once, at the end of the top
  # directory. A module added at that point would have it written twice.
  if(TARGET generate_qmlls_build_ini_file)
    cmake_language(DEFER DIRECTORY "${CMAKE_BINARY_DIR}" CANCEL_CALL qmlls_build_ini_generation_id)
  endif()
endfunction()

# Runs at the end of the directory, when `qt_add_qml_module` and
# `target_link_libraries` of the tested target have happened.
function(_cute_test_library target)
  set(_lib ${target}_testlib)
  get_property(_tests DIRECTORY PROPERTY CUTE_TESTS_OF_${target})
  get_target_property(_uri ${target} QT_QML_MODULE_URI)

  if(NOT TARGET ${_lib})
    get_target_property(_app ${target} CUTE_SOURCES)
    set(_gen_dir "${CMAKE_CURRENT_BINARY_DIR}/cute_gen/${target}.testlib")
    file(MAKE_DIRECTORY "${_gen_dir}")
    _cute_generated(_generated "${_gen_dir}" ${_app})
    _cute_flags(_flags _bindings)
    add_custom_command(
      OUTPUT ${_generated}
      COMMAND "${CUTE_COMPILER}" compile ${_app} --for-tests --out-dir "${_gen_dir}" ${_flags}
      DEPENDS ${_app} ${_bindings} "${CUTE_COMPILER}"
      COMMENT "cutec: ${_lib}"
      VERBATIM)

    # A QML module registers its types when the library is loaded, so all of it
    # has to be linked, which only a static library needs help with.
    if(_uri)
      add_library(${_lib} STATIC ${_generated})
    else()
      add_library(${_lib} OBJECT ${_generated})
    endif()
    set_target_properties(${_lib} PROPERTIES AUTOMOC ON)
    target_include_directories(${_lib} PUBLIC "${_gen_dir}" "${CUTE_RUNTIME_DIR}"
      $<TARGET_PROPERTY:${target},INCLUDE_DIRECTORIES>)
    target_compile_features(${_lib} PUBLIC cxx_std_20)
    target_compile_definitions(${_lib} PUBLIC $<TARGET_PROPERTY:${target},COMPILE_DEFINITIONS>)
    target_compile_options(${_lib} PUBLIC $<TARGET_PROPERTY:${target},COMPILE_OPTIONS>
      $<$<CXX_COMPILER_ID:GNU,Clang,AppleClang>:-fwrapv>)
    target_link_libraries(${_lib} PUBLIC $<TARGET_PROPERTY:${target},LINK_LIBRARIES>)
    _cute_precompile(${_lib} "${_app}")
    if(_uri)
      _cute_test_qml_module(${_lib} ${target})
    endif()
  endif()

  foreach(_test IN LISTS _tests)
    if(_uri)
      target_link_libraries(${_test} PRIVATE "$<LINK_LIBRARY:WHOLE_ARCHIVE,${_lib}>" Qt6::Test)
    else()
      target_link_libraries(${_test} PRIVATE ${_lib} Qt6::Test)
    endif()
  endforeach()
endfunction()

function(cute_add_test name)
  cmake_parse_arguments(PARSE_ARGV 1 _arg "" "TARGET" "FILES;HELPERS")
  if(NOT _arg_TARGET OR NOT _arg_FILES OR _arg_UNPARSED_ARGUMENTS)
    message(FATAL_ERROR
      "usage: cute_add_test(<name> TARGET <executable> FILES <test.cute>... [HELPERS <helper.cute>...])")
  endif()
  if(NOT TARGET ${_arg_TARGET})
    message(FATAL_ERROR "cute_add_test: there is no target `${_arg_TARGET}`")
  endif()
  get_target_property(_type ${_arg_TARGET} TYPE)
  if(NOT _type STREQUAL "EXECUTABLE")
    message(FATAL_ERROR "cute_add_test: `${_arg_TARGET}` is not an executable; libraries cannot be tested yet")
  endif()
  get_target_property(_app ${_arg_TARGET} CUTE_SOURCES)
  if(NOT _app)
    message(FATAL_ERROR "cute_add_test: call cute_target_sources(${_arg_TARGET} ...) first")
  endif()
  if(NOT CMAKE_TESTING_ENABLED)
    message(FATAL_ERROR "cute_add_test: call enable_testing() in the top CMakeLists.txt first")
  endif()

  find_package(Qt6 REQUIRED COMPONENTS Test)
  _cute_flags(_flags _bindings)
  set(_helpers)
  set(_helper_flags)
  foreach(_file IN LISTS _arg_HELPERS)
    get_filename_component(_abs "${_file}" ABSOLUTE BASE_DIR "${CMAKE_CURRENT_SOURCE_DIR}")
    list(APPEND _helpers "${_abs}")
    list(APPEND _helper_flags --helper "${_abs}")
  endforeach()

  # One library per tested target and directory, however many calls.
  get_property(_tests DIRECTORY PROPERTY CUTE_TESTS_OF_${_arg_TARGET})
  if(NOT _tests)
    cmake_language(EVAL CODE "cmake_language(DEFER CALL _cute_test_library [[${_arg_TARGET}]])")
  endif()
  set(_lib_gen "${CMAKE_CURRENT_BINARY_DIR}/cute_gen/${_arg_TARGET}.testlib")

  foreach(_file IN LISTS _arg_FILES)
    get_filename_component(_abs "${_file}" ABSOLUTE BASE_DIR "${CMAKE_CURRENT_SOURCE_DIR}")
    get_filename_component(_stem "${_file}" NAME_WLE)
    set(_exe "${name}.${_stem}")
    set(_gen_dir "${CMAKE_CURRENT_BINARY_DIR}/cute_gen/${_exe}.test")
    file(MAKE_DIRECTORY "${_gen_dir}")
    _cute_generated(_generated "${_gen_dir}" ${_helpers} "${_abs}")
    add_custom_command(
      OUTPUT ${_generated}
      COMMAND "${CUTE_COMPILER}" compile ${_app} ${_helper_flags} --test "${_abs}" --tests-only
        --out-dir "${_gen_dir}" ${_flags}
      DEPENDS ${_app} ${_helpers} "${_abs}" ${_bindings} "${CUTE_COMPILER}"
      COMMENT "cutec: ${_exe}"
      VERBATIM)

    add_executable(${_exe} ${_generated})
    set_property(DIRECTORY APPEND PROPERTY CUTE_TESTS_OF_${_arg_TARGET} ${_exe})
    set_target_properties(${_exe} PROPERTIES AUTOMOC ON)
    target_include_directories(${_exe} PRIVATE "${_gen_dir}" "${_lib_gen}")
    # `async test` needs QCoro even when the app does not.
    foreach(_source IN LISTS _helpers _abs)
      set_property(DIRECTORY APPEND PROPERTY CMAKE_CONFIGURE_DEPENDS "${_source}")
      file(STRINGS "${_source}" _async REGEX "async[ \t]+(test|fn)")
      if(_async)
        find_package(QCoro6 REQUIRED COMPONENTS Core)
        target_link_libraries(${_exe} PRIVATE QCoro::Core)
      endif()
    endforeach()

    # The tests of an executable are listed by running it after each build.
    set(_list "${CMAKE_CURRENT_BINARY_DIR}/${_exe}_tests.cmake")
    add_custom_command(TARGET ${_exe} POST_BUILD
      COMMAND "${CMAKE_COMMAND}" -E env QT_QPA_PLATFORM=offscreen
        "${CMAKE_COMMAND}" "-DEXE=$<TARGET_FILE:${_exe}>" "-DOUT=${_list}" "-DNAME=${_exe}"
        -P "${CMAKE_CURRENT_FUNCTION_LIST_DIR}/CuteTestDiscover.cmake"
      VERBATIM)
    set(_include "${CMAKE_CURRENT_BINARY_DIR}/${_exe}_include.cmake")
    file(WRITE "${_include}"
      "if(EXISTS [==[${_list}]==])\n"
      "  include([==[${_list}]==])\n"
      "else()\n"
      "  add_test(${_exe}_NOT_BUILT ${_exe}_NOT_BUILT)\n"
      "endif()\n")
    set_property(DIRECTORY APPEND PROPERTY TEST_INCLUDE_FILES "${_include}")

    if(NOT TARGET check)
      add_custom_target(check
        COMMAND "${CMAKE_CTEST_COMMAND}" --output-on-failure "$<$<BOOL:$<CONFIG>>:-C;$<CONFIG>>"
        WORKING_DIRECTORY "${CMAKE_BINARY_DIR}"
        COMMAND_EXPAND_LISTS USES_TERMINAL VERBATIM)
    endif()
    add_dependencies(check ${_exe})
  endforeach()
endfunction()
