//! 倒放一下 —— 音频进来，倒着出去。
//!
//! 基于 ffmpeg `areverse` 滤镜的桌面小工具（Rust / egui 版）。

// Windows 下作为 GUI 程序运行，避免双击时弹出黑色命令行窗口。
#![windows_subsystem = "windows"]

mod app;
mod ffmpeg;
mod processor;

use eframe::egui;

fn main() -> eframe::Result<()> {
    let args: Vec<String> = std::env::args().skip(1).collect();
    ffmpeg::diag(&format!("startup args={:?}", args));

    let options = eframe::NativeOptions {
        viewport: egui::ViewportBuilder::default()
            .with_title("倒放一下")
            .with_inner_size([420.0, 300.0])
            .with_min_inner_size([380.0, 260.0])
            .with_resizable(true)
            .with_drag_and_drop(true),
        ..Default::default()
    };

    eframe::run_native(
        "倒放一下",
        options,
        Box::new(move |cc| {
            setup_fonts(&cc.egui_ctx);
            Ok(Box::new(app::ReverseAudioApp::new(args.clone())))
        }),
    )
}

/// 加载系统中文字体，避免中文显示为方块。
fn setup_fonts(ctx: &egui::Context) {
    let mut fonts = egui::FontDefinitions::default();
    let candidates = [
        "C:/Windows/Fonts/msyh.ttc",
        "C:/Windows/Fonts/msyhbd.ttc",
        "/usr/share/fonts/opentype/noto/NotoSansCJK-Regular.ttc",
        "/usr/share/fonts/truetype/wqy/wqy-microhei.ttc",
        "/System/Library/Fonts/PingFang.ttc",
    ];
    for path in candidates {
        if let Ok(bytes) = std::fs::read(path) {
            fonts
                .font_data
                .insert("cjk".to_owned(), egui::FontData::from_owned(bytes).into());
            fonts
                .families
                .entry(egui::FontFamily::Proportional)
                .or_default()
                .insert(0, "cjk".to_owned());
            fonts
                .families
                .entry(egui::FontFamily::Monospace)
                .or_default()
                .insert(0, "cjk".to_owned());
            ffmpeg::diag(&format!("font loaded from {}", path));
            break;
        }
    }
    ctx.set_fonts(fonts);
}
