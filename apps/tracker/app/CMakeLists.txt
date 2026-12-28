# The widgets program.
qt_add_executable(tracker)
cute_target_sources(tracker
    main.cute
    main_window.cute
    workspace.cute
    task_model.cute
    editor.cute
    board.cute
    prompts.cute
    preferences.cute
    settings_dialog.cute
    USES tracker_models tracker_storage tracker_dashboard)
target_link_libraries(tracker PRIVATE Qt6::Widgets)

cute_add_test(app TARGET tracker HELPERS ../test/fakes.cute ../test/appfakes.cute ../test/netfakes.cute
    FILES ../test/window_test.cute ../test/remote_test.cute ../test/drag_test.cute ../test/dialog_test.cute)
# The window test against the real server program needs it built.
add_dependencies(app.remote_test tracker-server)
