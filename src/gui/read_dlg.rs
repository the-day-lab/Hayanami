//! データ整理の「読み込み設定」：見出し行・何行目まで・何列目まで読むかを決めて読み込み直す。
//! ドロップやファイルを開いたときは今までどおり全部自動で、ここで決めたソースだけが指定に従う

use super::app::App;
use super::dialogs::dialog_builder;
use super::state::{Source, source_label};
use super::{msgbox, platform, theme};
use egui::{Color32, RichText, ScrollArea, TextEdit, ViewportId, vec2};
use hayanami::core::parser::{Preview, ReadOptions, preview};
use hayanami::tr;

/// 先頭から見せる行数
const PREVIEW_LINES: usize = 200;
/// 1 行に見せる文字数（長い行で窓が重くならないよう）
const PREVIEW_CHARS: usize = 300;

pub fn t_read_opts() -> &'static str {
    tr!("読み込み設定", "Read Settings")
}

/// 見出し行の決め方
#[derive(Clone, Copy, PartialEq)]
enum HeaderMode {
    Auto,
    None,
    Line,
}

/// 読み込み設定の窓の状態
pub struct ReadDlg {
    /// 対象のソースの通し番号
    id: u64,
    /// まとめて読んでいるファイルの数（指定はすべてに当てる）
    files: usize,
    /// 1 本目のファイルの先頭（読めなければ None）
    preview: Option<Preview>,
    mode: HeaderMode,
    header: String,
    last_row: String,
    last_col: String,
}

fn text_of(v: Option<usize>) -> String {
    v.map(|n| n.to_string()).unwrap_or_default()
}

/// 空欄は None、1 以上の整数は Some。それ以外は Err
fn parse_count(s: &str) -> Result<Option<usize>, ()> {
    let s = s.trim();
    if s.is_empty() {
        return Ok(None);
    }
    match s.parse::<usize>() {
        Ok(n) if n > 0 => Ok(Some(n)),
        _ => Err(()),
    }
}

impl ReadDlg {
    pub fn new(src: &Source) -> Self {
        let r = src.read;
        let (mode, header) = match r.header {
            None => (HeaderMode::Auto, String::new()),
            Some(0) => (HeaderMode::None, String::new()),
            Some(n) => (HeaderMode::Line, n.to_string()),
        };
        Self {
            id: src.id,
            files: src.files.len(),
            preview: src.files.first().and_then(|f| preview(f, PREVIEW_LINES)),
            mode,
            header,
            last_row: text_of(r.last_row),
            last_col: text_of(r.last_col),
        }
    }

    /// 入力から指定を作る。読めない値があればその説明
    fn options(&self) -> Result<ReadOptions, &'static str> {
        let header = match self.mode {
            HeaderMode::Auto => None,
            HeaderMode::None => Some(0),
            HeaderMode::Line => match parse_count(&self.header) {
                Ok(Some(n)) => Some(n),
                _ => {
                    return Err(tr!(
                        "見出し行は 1 以上の行番号で入力してください。",
                        "Enter the header row as a line number of 1 or more."
                    ));
                }
            },
        };
        let bad = tr!(
            "「行目まで」「列目まで」は 1 以上の整数か、空欄にしてください。",
            "\"Up to row\" and \"Up to column\" must be a whole number of 1 or more, or empty."
        );
        let last_row = parse_count(&self.last_row).map_err(|()| bad)?;
        let last_col = parse_count(&self.last_col).map_err(|()| bad)?;
        if let (Some(h), Some(last)) = (header, last_row)
            && h >= last
        {
            return Err(tr!(
                "「行目まで」は見出し行より後ろの行にしてください。",
                "\"Up to row\" must be after the header row."
            ));
        }
        Ok(ReadOptions {
            header,
            last_row,
            last_col,
        })
    }

    /// 今の入力での見出し行（ファイルの行番号、1 から）。見せ方の目安なので、読めない値は無視する
    fn shown_header(&self) -> Option<usize> {
        match self.mode {
            HeaderMode::Auto => self.preview.as_ref().and_then(|p| p.auto_header),
            HeaderMode::None => None,
            HeaderMode::Line => parse_count(&self.header).ok().flatten(),
        }
    }
}

impl App {
    /// 読み込み設定（データ整理の上に重ねるモーダル）。閉じたら false
    pub(super) fn read_opts_ui(&mut self, ctx: &egui::Context, d: &mut ReadDlg) -> bool {
        let Some(idx) = self.sources.iter().position(|s| s.id == d.id) else {
            return false;
        };
        let name = source_label(&self.sources, idx);
        let id = ViewportId::from_hash_of("read_opts");
        let builder = dialog_builder(ctx, id, t_read_opts(), 560.0, 560.0, true);
        let mut open = true;
        let mut apply = None;
        ctx.show_viewport_immediate(id, builder, |ui, _| {
            if ui.input(|i| i.viewport().close_requested() || i.key_pressed(egui::Key::Escape)) {
                open = false;
            }
            egui::CentralPanel::default()
                .frame(egui::Frame::NONE.fill(theme::btnface()).inner_margin(8.0))
                .show(ui, |ui| {
                    ui.add_enabled_ui(!msgbox::is_open(), |ui| {
                        read_opts_body(ui, d, &name, &mut open, &mut apply);
                    });
                });
        });
        if let Some(opts) = apply {
            self.apply_read_opts(idx, opts);
        }
        open
    }

    /// 指定を付けて読み込み直す。読めたら指定を入れ替え、読めなければ前の設定と内容のまま
    fn apply_read_opts(&mut self, idx: usize, opts: ReadOptions) {
        let Some(s) = self.sources.get_mut(idx) else {
            return;
        };
        if s.read == opts {
            return;
        }
        s.read_next = Some(opts);
        self.reload(&[idx]);
        self.status = tr!(
            "読み込み設定を変えて読み込み直しています...",
            "Reloading with the new read settings..."
        )
        .to_string();
    }
}

/// 窓の中身。適用を押したら apply に指定を入れて閉じる
fn read_opts_body(
    ui: &mut egui::Ui,
    d: &mut ReadDlg,
    name: &str,
    open: &mut bool,
    apply: &mut Option<ReadOptions>,
) {
    ui.label(if d.files > 1 {
        tr!(
            format!("{name}（{} 本のファイルすべてに同じ指定を使う）", d.files),
            format!("{name} (the same settings apply to all {} files)", d.files)
        )
    } else {
        name.to_string()
    });
    ui.label(
        RichText::new(tr!(
            "行をクリックすると、その行を見出しにする。空行も 1 行と数える",
            "Click a line to use it as the header. Blank lines are counted too"
        ))
        .weak(),
    );
    ui.add_space(4.0);
    let header = d.shown_header();
    let last_row = parse_count(&d.last_row).ok().flatten();
    let list_h = (ui.available_height() - 140.0).max(120.0);
    let mut clicked = None;
    egui::Frame::NONE
        .fill(theme::plot_bg())
        .stroke(egui::Stroke::new(1.0, Color32::GRAY))
        .show(ui, |ui| {
            let w = ui.available_width();
            ui.set_min_size(vec2(w, list_h));
            ui.set_max_size(vec2(w, list_h));
            let Some(p) = &d.preview else {
                ui.label(tr!(
                    "ファイルを開けないため、先頭を表示できません。",
                    "The file cannot be opened, so its first lines cannot be shown."
                ));
                return;
            };
            ScrollArea::both().auto_shrink(false).show(ui, |ui| {
                for (i, line) in p.lines.iter().enumerate() {
                    let n = i + 1;
                    // 見出しより前と、読む範囲より後ろの行は薄くする（読まない行）
                    let outside = header.is_some_and(|h| n < h) || last_row.is_some_and(|l| n > l);
                    let text: String = line.chars().take(PREVIEW_CHARS).collect();
                    let mut text = RichText::new(text);
                    if outside {
                        text = text.weak();
                    }
                    ui.horizontal(|ui| {
                        ui.add_sized(
                            [40.0, 18.0],
                            egui::Label::new(RichText::new(n.to_string()).weak()),
                        );
                        if ui.selectable_label(header == Some(n), text).clicked() {
                            clicked = Some(n);
                        }
                    });
                }
            });
        });
    if let Some(n) = clicked {
        d.mode = HeaderMode::Line;
        d.header = n.to_string();
    }
    ui.add_space(4.0);
    if let Some(p) = &d.preview {
        let auto = match (p.auto_header, p.auto_data) {
            (Some(h), Some(r)) => tr!(
                format!(
                    "自動の判定：見出し {h} 行目、データ {r} 行目から、{} 列",
                    p.columns
                ),
                format!(
                    "Auto: header on line {h}, data from line {r}, {} columns",
                    p.columns
                )
            ),
            (None, Some(r)) => tr!(
                format!(
                    "自動の判定：見出しなし、データ {r} 行目から、{} 列",
                    p.columns
                ),
                format!("Auto: no header, data from line {r}, {} columns", p.columns)
            ),
            _ => tr!("自動の判定：表が見つからない", "Auto: no table found").to_string(),
        };
        ui.label(auto);
    }
    ui.add_space(4.0);
    egui::Grid::new("read_opts_grid")
        .num_columns(2)
        .spacing([8.0, 6.0])
        .show(ui, |ui| {
            ui.label(tr!("見出し行", "Header row"));
            ui.horizontal(|ui| {
                ui.radio_value(&mut d.mode, HeaderMode::Auto, tr!("自動", "Auto"));
                ui.radio_value(&mut d.mode, HeaderMode::None, tr!("なし", "None"));
                ui.radio_value(&mut d.mode, HeaderMode::Line, tr!("指定", "Line"));
                let r = ui.add_enabled(
                    d.mode == HeaderMode::Line,
                    TextEdit::singleline(&mut d.header).desired_width(60.0),
                );
                ui.label(tr!("行目", "")).on_hover_text(tr!(
                    "データは見出しの次からの、最初の数値の行から読む（単位の行などは飛ばす）",
                    "Data starts at the first numeric line after the header (unit lines are skipped)"
                ));
                if r.gained_focus() {
                    d.mode = HeaderMode::Line;
                }
            });
            ui.end_row();
            ui.label(tr!("読む行", "Rows"));
            ui.horizontal(|ui| {
                ui.add(TextEdit::singleline(&mut d.last_row).desired_width(80.0));
                ui.label(tr!("行目まで（空欄は最後まで）", "= last line (empty: to the end)"));
            });
            ui.end_row();
            ui.label(tr!("読む列", "Columns"));
            ui.horizontal(|ui| {
                ui.add(TextEdit::singleline(&mut d.last_col).desired_width(80.0));
                ui.label(tr!("列目まで（空欄はすべて）", "= last column (empty: all)"));
            });
            ui.end_row();
        });
    ui.add_space(8.0);
    ui.horizontal(|ui| {
        let w = (ui.available_width() - 16.0) / 3.0;
        let ok = ui.add_sized(
            [w, 28.0],
            egui::Button::new(tr!("適用（読み込み直す）", "Apply (reload)")),
        );
        if ok.clicked() {
            match d.options() {
                Ok(o) => {
                    *apply = Some(o);
                    *open = false;
                }
                Err(e) => platform::warn(e),
            }
        }
        let auto = ui.add_sized(
            [w, 28.0],
            egui::Button::new(tr!("自動に戻す", "Reset to auto")),
        );
        if auto
            .on_hover_text(tr!(
                "ドロップしたときと同じ、全部自動の読み方に戻して読み込み直す",
                "Reload with the automatic settings used when a file is dropped"
            ))
            .clicked()
        {
            *apply = Some(ReadOptions::default());
            *open = false;
        }
        if ui
            .add_sized([w, 28.0], egui::Button::new(tr!("キャンセル", "Cancel")))
            .clicked()
        {
            *open = false;
        }
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    fn dlg(mode: HeaderMode, header: &str, row: &str, col: &str) -> ReadDlg {
        ReadDlg {
            id: 0,
            files: 1,
            preview: None,
            mode,
            header: header.into(),
            last_row: row.into(),
            last_col: col.into(),
        }
    }

    #[test]
    fn options_from_input() {
        let o = dlg(HeaderMode::Line, " 3 ", "10", "").options().unwrap();
        assert_eq!(
            o,
            ReadOptions {
                header: Some(3),
                last_row: Some(10),
                last_col: None
            }
        );
        assert!(
            dlg(HeaderMode::Auto, "x", "", "")
                .options()
                .unwrap()
                .is_auto()
        );
        assert_eq!(
            dlg(HeaderMode::None, "", "", "2").options().unwrap().header,
            Some(0)
        );
        assert!(dlg(HeaderMode::Line, "", "", "").options().is_err());
        assert!(dlg(HeaderMode::Auto, "", "0", "").options().is_err());
        assert!(dlg(HeaderMode::Auto, "", "", "a").options().is_err());
        // 見出しより前で終わる範囲は読めない
        assert!(dlg(HeaderMode::Line, "5", "5", "").options().is_err());
    }
}
