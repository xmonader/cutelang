# `cute_add_test(... USES library)`: a test imports what the tested target does
# not use.
add_library(meter STATIC)
cute_target_sources(meter MODULE Meter meter.cute)
target_link_libraries(meter PUBLIC Qt6::Core)

add_library(fakes STATIC)
cute_target_sources(fakes MODULE Fakes fakes.cute)
target_link_libraries(fakes PUBLIC Qt6::Core)

# A library for tests that itself uses the tested one.
add_library(rig STATIC)
cute_target_sources(rig MODULE Rig rig.cute USES meter)

# A program that uses no library at all, and one that uses `meter`.
qt_add_executable(kiosk)
cute_target_sources(kiosk kiosk.cute)
target_link_libraries(kiosk PRIVATE Qt6::Core)
qt_add_executable(gas_meter)
cute_target_sources(gas_meter gas_meter.cute USES meter)

cute_add_test(kiosk TARGET kiosk USES fakes FILES test/kiosk_test.cute)
cute_add_test(meter TARGET meter USES rig fakes meter FILES test/meter_test.cute)
cute_add_test(gas_meter TARGET gas_meter USES rig FILES test/gas_meter_test.cute)
