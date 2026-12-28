# `cute_add_test`, included by CuteConfig.cmake.
#
# The tests of a library with a MODULE link the library. The sources of a tested
# executable are compiled once, without `fn main`, into the library
# `<target>_testlib`; for a `qt_add_qml_module` target that is a QML module of
# the same URI with the same files. Each test executable adds its own file and
# the helper files, and links one of the two.

# How cutec is told what to compile: the files themselves, or a manifest when
# modules are involved. `extra` names libraries that only the test files import;
# it, `helpers` and `test` are empty for the shared build.
function(_cute_input out_args out_depends manifest target extra helpers test)
  get_target_property(_app ${target} CUTE_SOURCES)
  get_target_property(_module ${target} CUTE_MODULE)
  get_target_property(_uses ${target} CUTE_USES)
  if(NOT _uses)
    set(_uses)
  endif()
  list(APPEND _uses ${extra})
  list(REMOVE_DUPLICATES _uses)
  if(NOT _module AND NOT _uses)
    set(_args ${_app})
    foreach(_helper IN LISTS helpers)
      list(APPEND _args --helper "${_helper}")
    endforeach()
    if(test)
      list(APPEND _args --test "${test}")
    endif()
    set(_depends ${_app})
  else()
    _cute_uses(cute_add_test ${target} _lines _needs ${_uses})
    set(_content "")
    if(_module)
      string(APPEND _content "module ${_module}\n")
    endif()
    foreach(_source IN LISTS _app)
      string(APPEND _content "source ${_source}\n")
    endforeach()
    string(APPEND _content "${_lines}")
    foreach(_helper IN LISTS helpers)
      string(APPEND _content "helper ${_helper}\n")
    endforeach()
    if(test)
      string(APPEND _content "test ${test}\n")
    endif()
    _cute_manifest("${manifest}" "${_content}")
    set(_args --manifest "${manifest}")
    set(_depends "${manifest}" ${_app} ${_needs})
  endif()
  set(${out_args} ${_args} PARENT_SCOPE)
  set(${out_depends} ${_depends} ${helpers} ${test} PARENT_SCOPE)
endfunction()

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
    _cute_flags(_flags _tools)
    _cute_input(_input _depends "${CMAKE_CURRENT_BINARY_DIR}/cute_gen/${_lib}.manifest" ${target} "" "" "")
    add_custom_command(
      OUTPUT ${_generated}
      COMMAND "${CUTE_COMPILER}" compile ${_input} --for-tests --out-dir "${_gen_dir}" ${_flags}
      DEPENDS ${_depends} ${_tools}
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
  cmake_parse_arguments(PARSE_ARGV 1 _arg "" "TARGET" "FILES;HELPERS;USES")
  if(NOT _arg_TARGET OR NOT _arg_FILES OR _arg_UNPARSED_ARGUMENTS)
    message(FATAL_ERROR
      "usage: cute_add_test(<name> TARGET <executable> FILES <test.cute>... "
      "[HELPERS <helper.cute>...] [USES <library>...])")
  endif()
  if(NOT TARGET ${_arg_TARGET})
    message(FATAL_ERROR "cute_add_test: there is no target `${_arg_TARGET}`")
  endif()
  get_target_property(_type ${_arg_TARGET} TYPE)
  get_target_property(_module ${_arg_TARGET} CUTE_MODULE)
  if(NOT _type STREQUAL "EXECUTABLE" AND NOT _module)
    message(FATAL_ERROR "cute_add_test: the library `${_arg_TARGET}` needs a MODULE to be tested")
  endif()
  get_target_property(_app ${_arg_TARGET} CUTE_SOURCES)
  if(NOT _app)
    message(FATAL_ERROR "cute_add_test: call cute_target_sources(${_arg_TARGET} ...) first")
  endif()
  # The tested library is linked anyway.
  set(_extra ${_arg_USES})
  list(REMOVE_ITEM _extra ${_arg_TARGET})
  if(NOT CMAKE_TESTING_ENABLED)
    message(FATAL_ERROR "cute_add_test: call enable_testing() in the top CMakeLists.txt first")
  endif()

  find_package(Qt6 REQUIRED COMPONENTS Test)
  _cute_flags(_flags _tools)
  set(_helpers)
  foreach(_file IN LISTS _arg_HELPERS)
    get_filename_component(_abs "${_file}" ABSOLUTE BASE_DIR "${CMAKE_CURRENT_SOURCE_DIR}")
    list(APPEND _helpers "${_abs}")
  endforeach()

  # The library of the tested executable is made at the end of the directory.
  if(NOT _module)
    get_property(_tests DIRECTORY PROPERTY CUTE_TESTS_OF_${_arg_TARGET})
    if(NOT _tests)
      cmake_language(EVAL CODE "cmake_language(DEFER CALL _cute_test_library [[${_arg_TARGET}]])")
    endif()
  endif()
  set(_lib_gen "${CMAKE_CURRENT_BINARY_DIR}/cute_gen/${_arg_TARGET}.testlib")

  foreach(_file IN LISTS _arg_FILES)
    get_filename_component(_abs "${_file}" ABSOLUTE BASE_DIR "${CMAKE_CURRENT_SOURCE_DIR}")
    get_filename_component(_stem "${_file}" NAME_WLE)
    set(_exe "${name}.${_stem}")
    set(_gen_dir "${CMAKE_CURRENT_BINARY_DIR}/cute_gen/${_exe}.test")
    file(MAKE_DIRECTORY "${_gen_dir}")
    _cute_generated(_generated "${_gen_dir}" ${_helpers} "${_abs}")
    _cute_input(_input _depends "${CMAKE_CURRENT_BINARY_DIR}/cute_gen/${_exe}.manifest" ${_arg_TARGET}
      "${_extra}" "${_helpers}" "${_abs}")
    add_custom_command(
      OUTPUT ${_generated}
      COMMAND "${CUTE_COMPILER}" compile ${_input} --tests-only --out-dir "${_gen_dir}" ${_flags}
      DEPENDS ${_depends} ${_tools}
      COMMENT "cutec: ${_exe}"
      VERBATIM)

    add_executable(${_exe} ${_generated})
    set_property(DIRECTORY APPEND PROPERTY CUTE_TESTS_OF_${_arg_TARGET} ${_exe})
    set_target_properties(${_exe} PROPERTIES AUTOMOC ON)
    if(_module)
      # What the library was built with, and it is linked whole: an importer of
      # it, as the tests are, gets only what is public.
      target_include_directories(${_exe} PRIVATE "${_gen_dir}"
        $<TARGET_PROPERTY:${_arg_TARGET},INCLUDE_DIRECTORIES>)
      target_compile_features(${_exe} PRIVATE cxx_std_20)
      target_compile_definitions(${_exe} PRIVATE $<TARGET_PROPERTY:${_arg_TARGET},COMPILE_DEFINITIONS>)
      target_compile_options(${_exe} PRIVATE $<TARGET_PROPERTY:${_arg_TARGET},COMPILE_OPTIONS>
        $<$<CXX_COMPILER_ID:GNU,Clang,AppleClang>:-fwrapv>)
      target_link_libraries(${_exe} PRIVATE ${_arg_TARGET}
        $<TARGET_PROPERTY:${_arg_TARGET},LINK_LIBRARIES> Qt6::Test)
      # Registers the QML types of a static library.
      _cute_static_plugin(_plugin ${_arg_TARGET})
      target_link_libraries(${_exe} PRIVATE ${_plugin})
      _cute_keep_qml(${_exe} PRIVATE ${_arg_TARGET})
    else()
      target_include_directories(${_exe} PRIVATE "${_gen_dir}" "${_lib_gen}")
      get_target_property(_uses ${_arg_TARGET} CUTE_USES)
      if(_uses)
        foreach(_used IN LISTS _uses)
          _cute_keep_qml(${_exe} PRIVATE ${_used})
        endforeach()
      endif()
    endif()
    foreach(_used IN LISTS _extra)
      _cute_static_plugin(_plugin ${_used})
      target_link_libraries(${_exe} PRIVATE ${_used} ${_plugin})
      _cute_keep_qml(${_exe} PRIVATE ${_used})
    endforeach()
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
