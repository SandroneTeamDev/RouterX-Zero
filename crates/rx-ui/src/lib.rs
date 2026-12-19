//! RouterX-Zero Slint UI: shared screens for desktop and Android.

slint::include_modules!();

pub use slint;

pub fn run() -> Result<(), slint::PlatformError> {
    use slint::ComponentHandle;
    let ui = MainWindow::new()?;
    ui.set_app_name(rx_core::greeting().into());
    ui.run()
}

#[cfg(target_os = "android")]
#[unsafe(no_mangle)]
pub fn android_main(android_app: slint::android::AndroidApp) {
    slint::android::init(android_app).unwrap();
    let ui = MainWindow::new().unwrap();
    ui.run().unwrap();
}
