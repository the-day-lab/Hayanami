//! Hayanami（波形ビューア）の起動処理

#![windows_subsystem = "windows"]

mod gui;

use std::sync::Arc;

/// Windows の日本語 UI フォント（Yu Gothic UI → Meiryo UI → MS UI Gothic の順に探す）
///   標準の太さの Yu Gothic UI は YuGothM.ttc にある（YuGothR.ttc は Yu Gothic と
///   Yu Gothic UI Semilight）。名前が一致しない書体へは代えない：同じファイルの
///   Yu Gothic は行間が広く、ボタンなどの文字が上に寄って見えるため。
fn load_japanese_font() -> Option<egui::FontData> {
    let dir = std::env::var_os("WINDIR")
        .map(std::path::PathBuf::from)
        .unwrap_or_else(|| "C:\\Windows".into())
        .join("Fonts");
    let candidates = [
        ("YuGothM.ttc", "Yu Gothic UI"),
        ("YuGothR.ttc", "Yu Gothic UI Semilight"),
        ("meiryo.ttc", "Meiryo UI"),
        ("msgothic.ttc", "MS UI Gothic"),
    ];
    for (file, family) in candidates {
        let Ok(bytes) = std::fs::read(dir.join(file)) else {
            continue;
        };
        let count = ttf_parser::fonts_in_collection(&bytes).unwrap_or(1);
        let index = (0..count).find(|&i| {
            ttf_parser::Face::parse(&bytes, i).is_ok_and(|f| {
                f.names().into_iter().any(|n| {
                    n.name_id == ttf_parser::name_id::FAMILY
                        && n.to_string().is_some_and(|s| s == family)
                })
            })
        });
        let Some(index) = index else {
            continue;
        };
        let mut fd = egui::FontData::from_owned(bytes);
        fd.index = index;
        return Some(fd);
    }
    None
}

fn setup_fonts(ctx: &egui::Context) {
    let mut fonts = egui::FontDefinitions::default();
    if let Some(fd) = load_japanese_font() {
        fonts.font_data.insert("jp".to_string(), Arc::new(fd));
        for fam in [egui::FontFamily::Proportional, egui::FontFamily::Monospace] {
            fonts
                .families
                .entry(fam)
                .or_default()
                .insert(0, "jp".to_string());
        }
    }
    ctx.set_fonts(fonts);
}

/// Windows の標準ダイアログに近い見た目（灰色の台紙・9pt 相当の文字）。
/// ライトとダークの両方の配色を作っておき、表示設定の選択で切り替える
fn setup_style(ctx: &egui::Context) {
    use egui::{Color32, Stroke, Theme};
    ctx.all_styles_mut(|style| {
        use egui::{FontId, TextStyle};
        style.text_styles = [
            (TextStyle::Small, FontId::proportional(10.0)),
            (TextStyle::Body, FontId::proportional(12.0)),
            (TextStyle::Button, FontId::proportional(12.0)),
            (TextStyle::Heading, FontId::proportional(16.0)),
            (TextStyle::Monospace, FontId::monospace(12.0)),
        ]
        .into();
        style.spacing.interact_size.y = 20.0;
    });
    for theme in [Theme::Light, Theme::Dark] {
        let dark = theme == Theme::Dark;
        ctx.set_visuals_of(
            theme,
            if dark {
                egui::Visuals::dark()
            } else {
                egui::Visuals::light()
            },
        );
        ctx.style_mut_of(theme, |style| {
            let face = gui::theme::btnface_of(dark);
            style.visuals.panel_fill = face;
            style.visuals.window_fill = face;
            // ボタン・コンボ・チェックボックスは白地＋灰色の枠（Windows 標準ボタンの配色）。
            // egui の既定は台紙とほぼ同じ灰色で、どこがボタンか見分けにくいため
            let w = &mut style.visuals.widgets;
            if dark {
                let text = Color32::from_gray(0xE0);
                w.noninteractive.fg_stroke.color = text;
                w.inactive.fg_stroke.color = text;
                w.inactive.bg_fill = Color32::from_gray(0x2E);
                w.inactive.weak_bg_fill = Color32::from_gray(0x30);
                w.inactive.bg_stroke = Stroke::new(1.0, Color32::from_gray(0x66));
                w.hovered.fg_stroke.color = Color32::WHITE;
                w.hovered.bg_fill = Color32::from_rgb(0x2A, 0x3F, 0x55);
                w.hovered.weak_bg_fill = Color32::from_rgb(0x2A, 0x3F, 0x55);
                w.hovered.bg_stroke = Stroke::new(1.0, Color32::from_rgb(0x4C, 0xA0, 0xE8));
                w.active.fg_stroke.color = Color32::WHITE;
                w.active.bg_fill = Color32::from_rgb(0x1F, 0x4E, 0x7A);
                w.active.weak_bg_fill = Color32::from_rgb(0x1F, 0x4E, 0x7A);
                w.active.bg_stroke = Stroke::new(1.0, Color32::from_rgb(0x4C, 0xA0, 0xE8));
                w.open.weak_bg_fill = Color32::from_rgb(0x1F, 0x4E, 0x7A);
                w.open.bg_stroke = Stroke::new(1.0, Color32::from_rgb(0x4C, 0xA0, 0xE8));
                style.visuals.selection.bg_fill = Color32::from_rgb(0x1F, 0x4E, 0x7A);
                style.visuals.selection.stroke =
                    Stroke::new(1.0, Color32::from_rgb(0x8C, 0xC8, 0xFF));
            } else {
                let text = Color32::from_gray(0x1A);
                w.noninteractive.fg_stroke.color = text;
                w.inactive.fg_stroke.color = text;
                w.inactive.bg_fill = Color32::WHITE;
                w.inactive.weak_bg_fill = Color32::from_gray(0xFD);
                w.inactive.bg_stroke = Stroke::new(1.0, Color32::from_gray(0xAD));
                w.hovered.fg_stroke.color = Color32::BLACK;
                w.hovered.bg_fill = Color32::from_rgb(0xE5, 0xF1, 0xFB);
                w.hovered.weak_bg_fill = Color32::from_rgb(0xE5, 0xF1, 0xFB);
                w.hovered.bg_stroke = Stroke::new(1.0, Color32::from_rgb(0x00, 0x78, 0xD7));
                w.active.fg_stroke.color = Color32::BLACK;
                w.active.bg_fill = Color32::from_rgb(0xCC, 0xE4, 0xF7);
                w.active.weak_bg_fill = Color32::from_rgb(0xCC, 0xE4, 0xF7);
                w.active.bg_stroke = Stroke::new(1.0, Color32::from_rgb(0x00, 0x54, 0x99));
                w.open.weak_bg_fill = Color32::from_rgb(0xCC, 0xE4, 0xF7);
                w.open.bg_stroke = Stroke::new(1.0, Color32::from_rgb(0x00, 0x54, 0x99));
                // 表（一覧）で選んだ行は薄い水色の地＋濃い青の文字（エクスプローラーの選択色）。
                // 文字色は入力欄のフォーカス枠にも使われるため、白にはしない（白地で枠が消える）
                style.visuals.selection.bg_fill = Color32::from_rgb(0xCC, 0xE8, 0xFF);
                style.visuals.selection.stroke =
                    Stroke::new(1.0, Color32::from_rgb(0x00, 0x54, 0x99));
            }
        });
    }
}

fn main() -> eframe::Result {
    // 試験用：画面を出さずに「ファイルを開く → CSV/TSV 形式で保存 → すべて保存」と同じ処理をする
    //   hayanami.exe --export-all <出力.csv|.tsv> <ファイル/フォルダ/ZIP>...
    let mut args: Vec<String> = std::env::args_os()
        .map(|a| a.to_string_lossy().into_owned())
        .collect();
    // --lang=ja / --lang=en で表示言語を指定できる（その回だけ。設定ファイルには残らない）
    let english = args
        .iter()
        .skip(1)
        .find_map(|a| a.strip_prefix("--lang="))
        .map(|lang| lang.eq_ignore_ascii_case("en"));
    // 残りの引数の並びが変わらないように、言語の指定は取り除く
    args.retain(|a| !a.starts_with("--lang="));

    if args.get(1).map(String::as_str) == Some("--export-all") && args.len() >= 4 {
        let system = || gui::config::LanguageMode::System.is_english();
        hayanami::core::lang::set_english(english.unwrap_or_else(system));
        // 日付の読み方は画面と同じ設定に従う
        let day_first = gui::config::load().settings.day_first;
        hayanami::core::time::set_day_first_by_default(day_first);
        let code = match hayanami::core::batch::export_all(&args[2], &args[3..]) {
            Ok(()) => 0,
            Err(e) => {
                let _ = std::fs::write(format!("{}.error.txt", args[2]), e);
                1
            }
        };
        std::process::exit(code);
    }

    // 前回の設定を引き継ぐ。表示言語の指定がなければ、設定ファイルの選び方に従う
    let config = gui::config::load();
    hayanami::core::lang::set_english(english.unwrap_or_else(|| config.language.is_english()));

    // 描画は DX12 に固定する（Vulkan が中途半端に入った環境（Windows Sandbox など）では
    // wgpu が Vulkan を選んで起動直後に落ちるため。GPU がなくても DX12 は WARP で動く）
    if std::env::var_os("WGPU_BACKEND").is_none() {
        // SAFETY: まだ他のスレッドを作っていない起動直後に設定する
        unsafe { std::env::set_var("WGPU_BACKEND", "dx12") };
    }
    // 画面への出力は DirectComposition を使う（窓へ直接出す既定の方式は、サイズ変更中に
    // 古い画面が引き伸ばされて中身がガクつくため）
    if std::env::var_os("WGPU_DX12_PRESENTATION_SYSTEM").is_none() {
        // SAFETY: 上と同じ（他のスレッドを作る前）
        unsafe { std::env::set_var("WGPU_DX12_PRESENTATION_SYSTEM", "Visual") };
    }

    let viewport = egui::ViewportBuilder::default()
        .with_title(gui::platform::window_title())
        .with_inner_size([1200.0, 680.0])
        .with_drag_and_drop(true);
    let viewport = gui::icon::with_app_icon(viewport);
    // 描画の先行は 1 コマまで（既定の 2 コマだと、窓のサイズ変更中に描画が 1 コマ余分に遅れ、
    // Windows が古い画面を引き伸ばして見せるため、ボタン類がぼやけてガクつく。egui issue #903）
    let wgpu_options = eframe::WgpuConfiguration {
        surface: eframe::SurfaceConfig::LOW_LATENCY,
        ..Default::default()
    };
    let options = eframe::NativeOptions {
        viewport,
        wgpu_options,
        ..Default::default()
    };
    eframe::run_native(
        gui::platform::APP_NAME_EN,
        options,
        Box::new(|cc| {
            setup_fonts(&cc.egui_ctx);
            setup_style(&cc.egui_ctx);
            let mut app = gui::app::App::new(cc, config);
            // 起動時に渡されたファイル・フォルダ・ZIP・レイアウトを読み込む（exe へのドラッグ＆ドロップ）
            let files: Vec<std::path::PathBuf> = args
                .iter()
                .skip(1)
                .filter(|a| !a.starts_with("--"))
                .map(std::path::PathBuf::from)
                .collect();
            app.open_paths(files);
            Ok(Box::new(app))
        }),
    )
}
