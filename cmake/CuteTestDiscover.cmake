# Writes one `add_test` per test function of a Cute test executable:
#   cmake -DEXE=<exe> -DOUT=<file> -DNAME=<prefix> -P CuteTestDiscover.cmake
execute_process(COMMAND "${EXE}" -functions OUTPUT_VARIABLE _out RESULT_VARIABLE _result)
if(NOT _result EQUAL 0)
  message(FATAL_ERROR "cannot list the tests of ${EXE}: ${_result}")
endif()
string(REGEX MATCHALL "[A-Za-z0-9_]+\\(\\)" _tests "${_out}")
set(_lines "")
foreach(_test IN LISTS _tests)
  string(REPLACE "()" "" _test "${_test}")
  string(APPEND _lines
    "add_test([==[${NAME}.${_test}]==] [==[${EXE}]==] ${_test})\n"
    "set_tests_properties([==[${NAME}.${_test}]==] PROPERTIES TIMEOUT 60\n"
    "  ENVIRONMENT \"QT_QPA_PLATFORM=offscreen;QTEST_DISABLE_STACK_DUMP=1\")\n")
endforeach()
file(WRITE "${OUT}" "${_lines}")
