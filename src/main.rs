#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

use cmc_private_quant_terminal::ui::app::CmcQuantApp;
use cmc_private_quant_terminal::ui::theme::apply_institutional_theme;
use std::sync::Arc;

fn build_sapphire_app_icon() -> egui::IconData {
    let side = 32usize;
    let mut rgba = vec![0u8; side * side * 4];
    let center = 15.5_f32;

    for y in 0..side {
        for x in 0..side {
            let fx = x as f32;
            let fy = y as f32;
            let dx = (fx - center).abs();
            let dy = (fy - center).abs();
            let idx = (y * side + x) * 4;

            // Rounded square sapphire badge
            let inside_badge = dx <= 14.0 && dy <= 14.0 && (dx.max(10.0) - 10.0).hypot(dy.max(10.0) - 10.0) <= 4.2;
            if !inside_badge {
                continue;
            }

            let manhattan = dx + dy;
            let (r, g, b, a) = if manhattan <= 3.0 {
                (235, 246, 255, 255)
            } else if manhattan <= 9.2 {
                (56, 136, 252, 255)
            } else if dx >= 12.4 || dy >= 12.4 {
                (38, 108, 224, 255)
            } else {
                (14, 48, 118, 255)
            };

            rgba[idx] = r;
            rgba[idx + 1] = g;
            rgba[idx + 2] = b;
            rgba[idx + 3] = a;
        }
    }

    egui::IconData {
        rgba,
        width: side as u32,
        height: side as u32,
    }
}

fn configure_korean_fonts(ctx: &egui::Context) {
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
                "cjk_primary".to_owned(),
                Arc::new(egui::FontData::from_owned(bytes)),
            );
            fonts
                .families
                .entry(egui::FontFamily::Proportional)
                .or_default()
                .insert(0, "cjk_primary".to_owned());
            fonts
                .families
                .entry(egui::FontFamily::Monospace)
                .or_default()
                .push("cjk_primary".to_owned());
            break;
        }
    }

    ctx.set_fonts(fonts);
}

/// Appends a line to `%LOCALAPPDATA%/CMCPrivateQuantTerminal/crash.log`. The release build has
/// no console (`windows_subsystem = "windows"`), so panics and eframe errors would otherwise
/// vanish without a trace.
fn append_crash_log(line: &str) {
    use std::io::Write;
    let path = cmc_private_quant_terminal::storage::default_sqlite_db_path().with_file_name("crash.log");
    if let Ok(mut f) = std::fs::OpenOptions::new().create(true).append(true).open(path) {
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
            .with_icon(Arc::new(build_sapphire_app_icon()))
            .with_inner_size([1500.0_f32, 920.0_f32])
            .with_min_inner_size([1140.0_f32, 720.0_f32]),
        ..Default::default()
    };

    let result = eframe::run_native(
        "CMC Private Quant Terminal",
        native_options,
        Box::new(move |cc| {
            apply_institutional_theme(&cc.egui_ctx);
            configure_korean_fonts(&cc.egui_ctx);
            Ok(Box::new(CmcQuantApp::new(Arc::clone(&rt))))
        }),
    );
    if let Err(e) = &result {
        append_crash_log(&format!("eframe exited with error: {e}"));
    }
    result
}
