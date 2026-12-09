use whispernet_rust::app::WhisperNetApp;

fn main() -> eframe::Result {
    let options = eframe::NativeOptions {
        viewport: egui::ViewportBuilder::default()
            .with_inner_size(egui::vec2(1100.0, 700.0))
            .with_min_inner_size(egui::vec2(800.0, 500.0)),
        ..Default::default()
    };

    eframe::run_native(
        "WhisperNet",
        options,
        Box::new(|_cc| Ok(Box::new(WhisperNetApp::new()))),
    )
}
