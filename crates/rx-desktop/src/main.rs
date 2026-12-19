use rx_ui::MainWindow;
use rx_ui::slint;
use slint::ComponentHandle;

fn main() -> Result<(), slint::PlatformError> {
    let ui = MainWindow::new()?;
    ui.set_app_name(rx_core::greeting().into());
    ui.set_running(true);
    ui.set_provider_count(34);
    ui.on_toggle_gateway({
        let ui = ui.as_weak();
        move || {
            if let Some(ui) = ui.upgrade() {
                ui.set_running(!ui.get_running());
            }
        }
    });
    ui.run()
}
