//! RouterX-Zero Android shell: Slint app behind android-activity.

#[cfg(target_os = "android")]
use rx_ui::MainWindow;
#[cfg(target_os = "android")]
use rx_ui::slint;

#[cfg(target_os = "android")]
#[unsafe(no_mangle)]
pub fn android_main(android_app: slint::android::AndroidApp) {
    use slint::ComponentHandle;
    slint::android::init(android_app).unwrap();
    let ui = MainWindow::new().unwrap();
    ui.run().unwrap();
}

pub fn app_name() -> &'static str {
    rx_core::greeting()
}
