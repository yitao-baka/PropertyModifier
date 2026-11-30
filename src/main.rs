#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod app;
#[cfg(windows)]
mod drop_target;
mod metadata;

slint::include_modules!();

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let ui = AppWindow::new()?;
    let controller = app::AppController::new(&ui);

    if let Some(path) = std::env::args_os().nth(1).map(std::path::PathBuf::from) {
        if path.is_file() {
            controller.open_initial(path);
        }
    }

    ui.run()?;
    Ok(())
}
