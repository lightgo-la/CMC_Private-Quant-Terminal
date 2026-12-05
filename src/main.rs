#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

use cmc_private_quant_terminal::icon::render_crest_rgba;
use cmc_private_quant_terminal::ui::app::CmcQuantApp;
use cmc_private_quant_terminal::ui::theme::apply_default_theme;
use std::sync::Arc;

fn build_window_icon() -> egui::IconData {
    let side = 64u32;
    egui::IconData {
        rgba: render_crest_rgba(side),
        width: side,
        height: side,
    }
}

fn configure_system_fonts(ctx: &egui::Context) {
    let mut fonts = egui::FontDefinitions::default();

    let candidate_paths = [
        r"C:\Windows\Fonts\malgun.ttf",
        r"C:\Windows\Fonts\NanumGothic.ttf",
        r"C:\Windows\Fonts\gulim.ttc",
        "/System/Library/Fonts/AppleSDGothicNeo.ttc",
        "/usr/share/fonts/opentype/noto/NotoSansCJK-Regular.ttc",
        "/usr/share/fonts/truetype/noto/NotoSansCJK-Regular.ttc",
        "/usr/share/fonts/truetype/nanum/NanumGothic.ttf",
    ];

    for path in candidate_paths {
        if let Ok(bytes) = std::fs::read(path) {
            fonts.font_data.insert(
                "system_primary".to_owned(),
                Arc::new(egui::FontData::from_owned(bytes)),
            );
            fonts
                .families
                .entry(egui::FontFamily::Proportional)
                .or_default()
                .insert(0, "system_primary".to_owned());
            fonts
                .families
                .entry(egui::FontFamily::Monospace)
                .or_default()
                .push("system_primary".to_owned());
            break;
        }
    }

    ctx.set_fonts(fonts);
}

/// Appends a line to `%LOCALAPPDATA%/CMCPrivateQuantTerminal/crash.log`. Release builds run
/// without a console (`windows_subsystem = "windows"`), so panics and eframe errors would
/// otherwise leave no diagnostic output.
fn append_crash_log(line: &str) {
    use std::io::Write;
    let path =
        cmc_private_quant_terminal::storage::default_sqlite_db_path().with_file_name("crash.log");
    if let Ok(mut f) = std::fs::OpenOptions::new()
        .create(true)
        .append(true)
        .open(path)
    {
        let _ = writeln!(f, "[{}] {line}", chrono::Utc::now().to_rfc3339());
    }
}

fn install_crash_logging() {
    let default_hook = std::panic::take_hook();
    std::panic::set_hook(Box::new(move |info| {
        let backtrace = std::backtrace::Backtrace::force_capture();
        append_crash_log(&format!("PANIC {info}\n{backtrace}"));
        default_hook(info);
    }));
}

fn main() -> eframe::Result<()> {
    install_crash_logging();
    let rt = Arc::new(
        tokio::runtime::Builder::new_multi_thread()
            .enable_all()
            .build()
            .expect("Tokio runtime initialization failed"),
    );

    let native_options = eframe::NativeOptions {
        viewport: egui::ViewportBuilder::default()
            .with_title("CMC Private Quant Terminal")
            .with_app_id("CMC Private Quant Terminal")
            .with_icon(Arc::new(build_window_icon()))
            .with_inner_size([1500.0_f32, 920.0_f32])
            .with_min_inner_size([1140.0_f32, 720.0_f32]),
        ..Default::default()
    };

    let result = eframe::run_native(
        "CMC Private Quant Terminal",
        native_options,
        Box::new(move |cc| {
            apply_default_theme(&cc.egui_ctx);
            configure_system_fonts(&cc.egui_ctx);
            Ok(Box::new(CmcQuantApp::new(Arc::clone(&rt))))
        }),
    );
    if let Err(e) = &result {
        append_crash_log(&format!("eframe exited with error: {e}"));
    }
    result
}
