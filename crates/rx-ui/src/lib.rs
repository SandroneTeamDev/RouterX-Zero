//! RouterX-Zero Slint UI: shared screens for desktop and Android.

slint::include_modules!();

pub use slint;

pub fn run() -> Result<(), slint::PlatformError> {
    use slint::ComponentHandle;
    let ui = MainWindow::new()?;
    ui.set_app_name(rx_core::greeting().into());
    ui.run()
}
