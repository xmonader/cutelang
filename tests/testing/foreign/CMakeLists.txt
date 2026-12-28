# What a failed assertion prints for types of another module: these fail on
# purpose.
add_library(paint STATIC)
cute_target_sources(paint MODULE Paint paint.cute)
target_link_libraries(paint PUBLIC Qt6::Core)

add_library(canvas STATIC)
cute_target_sources(canvas MODULE Canvas canvas.cute USES paint)

qt_add_executable(easel)
cute_target_sources(easel easel.cute USES paint canvas)

cute_add_test(easel TARGET easel FILES test/easel_test.cute)
cute_add_test(canvas TARGET canvas FILES test/canvas_test.cute)
