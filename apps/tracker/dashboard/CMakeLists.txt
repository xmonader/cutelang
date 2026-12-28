# The statistics view in QML.
add_library(tracker_dashboard ${TRACKER_LIBRARY_TYPE})
cute_target_sources(tracker_dashboard MODULE Dashboard dashboard.cute USES tracker_models)
qt_add_qml_module(tracker_dashboard
    URI Dashboard
    VERSION 1.0
    QML_FILES DashboardView.qml)
target_link_libraries(tracker_dashboard PUBLIC Qt6::Core Qt6::Qml Qt6::Quick Qt6::QuickControls2)

cute_add_test(dashboard TARGET tracker_dashboard HELPERS ../test/fakes.cute FILES ../test/dashboard_test.cute)
