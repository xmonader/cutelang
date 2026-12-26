# Programs that run real QML; scripts/run_examples.sh compares their stdout.
# One directory each: `main.cute` and friends, and `Main.qml` in module `Demo`.
file(GLOB _dirs CONFIGURE_DEPENDS RELATIVE "${CMAKE_CURRENT_SOURCE_DIR}" "${CMAKE_CURRENT_SOURCE_DIR}/*")
foreach(_dir IN LISTS _dirs)
  if(IS_DIRECTORY "${CMAKE_CURRENT_SOURCE_DIR}/${_dir}")
    add_subdirectory("${_dir}")
  endif()
endforeach()
