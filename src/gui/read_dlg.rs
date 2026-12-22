//! データ整理の「読み込み設定」：見出し行・何行目まで・何列目まで読むかを決めて読み込み直す。
//! ドロップやファイルを開いたときは今までどおり全部自動で、ここで決めたソースだけが指定に従う

use super::app::{App, size_grip_strip};
use super::dialogs::dialog_builder;
use super::state::{Source, source_label};
use super::{msgbox, platform, theme};
use egui::{Color32, RichText, ScrollArea, TextEdit, ViewportId, vec2};
use hayanami::core::parser::{Preview, ReadOptions, preview};
use hayanami::tr;

/// 先頭から見せる行数
const PREVIEW_LINES: usize = 200;
/// 1 つのセルに見せる文字数（長い値で重くならないよう。全体はセルに指を置くと出る）
const CELL_CHARS: usize = 40;
/// 列の幅の下限と上限・1 文字（半角）のおおよその幅
const COL_MIN: f32 = 48.0;
const COL_MAX: f32 = 220.0;
const CHAR_W: f32 = 7.5;
/// 行番号の列の幅・行の高さ
const NUM_W: f32 = 44.0;
const ROW_H: f32 = 20.0;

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
    /// 表の列ごとの左端の位置（preview から一度だけ作る）
    xs: Vec<f32>,
    mode: HeaderMode,
    header: String,
    first_row: String,
    last_row: String,
    first_col: String,
    last_col: String,
    /// 横軸を行番号にする
    row_axis: bool,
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
        // 読み込み直しの途中なら、適用を待っている指定を見せる
        let r = src.read_next.unwrap_or(src.read);
        let (mode, header) = match r.header {
            None => (HeaderMode::Auto, String::new()),
            Some(0) => (HeaderMode::None, String::new()),
            Some(n) => (HeaderMode::Line, n.to_string()),
        };
        let preview = src.files.first().and_then(|f| preview(f, PREVIEW_LINES));
        Self {
            id: src.id,
            files: src.files.len(),
            xs: preview.as_ref().map(column_offsets).unwrap_or_default(),
            preview,
            mode,
            header,
            first_row: text_of(r.first_row),
            last_row: text_of(r.last_row),
            first_col: text_of(r.first_col),
            last_col: text_of(r.last_col),
            row_axis: r.row_axis,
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
            "読む行・読む列は 1 以上の整数か、空欄にしてください。",
            "Rows and columns must be a whole number of 1 or more, or empty."
        );
        let first_row = parse_count(&self.first_row).map_err(|()| bad)?;
        let last_row = parse_count(&self.last_row).map_err(|()| bad)?;
        let first_col = parse_count(&self.first_col).map_err(|()| bad)?;
        let last_col = parse_count(&self.last_col).map_err(|()| bad)?;
        let h = ReadOptions {
            header,
            ..ReadOptions::default()
        }
        .header_line();
        if let (Some(h), Some(r)) = (h, first_row.or(last_row))
            && h >= r
        {
            return Err(tr!(
                "読む行は見出し行より後ろにしてください。",
                "The rows to read must be after the header row."
            ));
        }
        let reversed = |a: Option<usize>, b: Option<usize>| a.zip(b).is_some_and(|(a, b)| a > b);
        if reversed(first_row, last_row) || reversed(first_col, last_col) {
            return Err(tr!(
                "「から」は「まで」以下にしてください。",
                "The start must not be after the end."
            ));
        }
        Ok(ReadOptions {
            header,
            first_row,
            last_row,
            first_col,
            last_col,
            row_axis: self.row_axis,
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
            // 大きさを変えられるほかの窓と同じく、右下につまみを付ける
            size_grip_strip(ui, theme::btnface());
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
        // 読み込み直しの途中なら、適用を待っている指定と比べる
        if s.read_next.unwrap_or(s.read) == opts {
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

/// ファイルの先頭を表で見せる。上に列番号、左に行番号を固定で出す。
/// 列が千を超えることもあるので、見えている範囲のセルだけを描く。
/// 見出しの行は選択の色、読まない行・列（見出しより前、指定の範囲より後ろ）は薄い文字にする。
/// クリックした行の行番号（1 から）を返す
fn preview_table(
    ui: &mut egui::Ui,
    p: &Preview,
    xs: &[f32],
    header: Option<usize>,
    (first_row, last_row): (Option<usize>, Option<usize>),
    (first_col, last_col): (Option<usize>, Option<usize>),
) -> Option<usize> {
    let rows = p.cells.len();
    let cols = xs.len().saturating_sub(1);
    let width = xs.last().copied().unwrap_or(0.0);
    // 読む列の範囲の判定は、読み込みと同じものを使う
    let range = ReadOptions {
        first_col,
        last_col,
        ..ReadOptions::default()
    };
    let col_out = |c: usize| !range.col_in_range(c);
    let mut clicked = None;
    ScrollArea::both()
        .auto_shrink(false)
        .show_viewport(ui, |ui, vp| {
            let size = vec2(NUM_W + width, ROW_H * (rows + 1) as f32);
            let (rect, resp) = ui.allocate_exact_size(size, egui::Sense::click());
            let o = rect.min;
            let painter = ui.painter();
            let clip = painter.clip_rect();
            let v = ui.visuals();
            let font = egui::TextStyle::Body.resolve(ui.style());
            let (text_c, weak_c) = (v.text_color(), v.weak_text_color());
            let line_c = v.widgets.noninteractive.bg_stroke.color;
            // 固定の行・列は下のセルが透けないよう、不透明な色で塗る
            let fixed_bg = theme::btnface();
            // 見えている行・列の範囲（列の左端 xs は表の左からの位置）
            let r0 = ((vp.min.y / ROW_H) as usize).saturating_sub(1);
            let r1 = ((vp.max.y / ROW_H).ceil() as usize).min(rows);
            let c0 = xs[..cols]
                .partition_point(|&x| NUM_W + x <= vp.min.x)
                .saturating_sub(1);
            let c1 = xs[..cols].partition_point(|&x| NUM_W + x < vp.max.x);
            let col_x = |c: usize| o.x + NUM_W + xs[c];
            let col_w = |c: usize| xs[c + 1] - xs[c];
            let cell = |x: f32, y: f32, w: f32| {
                egui::Rect::from_min_size(egui::pos2(x, y), vec2(w, ROW_H))
            };
            let text = |r: egui::Rect, s: &str, c: Color32| {
                let s: String = s.chars().take(CELL_CHARS).collect();
                painter.with_clip_rect(r.shrink(2.0).intersect(clip)).text(
                    r.left_center() + vec2(4.0, 0.0),
                    egui::Align2::LEFT_CENTER,
                    s,
                    font.clone(),
                    c,
                );
            };
            for (r, line) in p.cells.iter().enumerate().take(r1).skip(r0) {
                let n = r + 1;
                let y = o.y + ROW_H * (r + 1) as f32;
                let skipped = header.is_some_and(|h| n < h)
                    || first_row.is_some_and(|f| n < f && header != Some(n))
                    || last_row.is_some_and(|l| n > l);
                if header == Some(n) {
                    let row = egui::Rect::from_min_size(egui::pos2(o.x, y), vec2(size.x, ROW_H));
                    painter.rect_filled(row, 0.0, v.selection.bg_fill);
                }
                for (c, value) in line.iter().enumerate().take(c1).skip(c0) {
                    let out = skipped || col_out(c);
                    let color = if out { weak_c } else { text_c };
                    text(cell(col_x(c), y, col_w(c)), value, color);
                }
                painter.hline(o.x..=o.x + size.x, y + ROW_H, (1.0, line_c));
            }
            for c in c0..c1 {
                painter.vline(col_x(c + 1), o.y..=o.y + size.y, (1.0, line_c));
            }
            // 上の列番号と左の行番号は、スクロールしても見える位置に描く
            let top = o.y + vp.min.y;
            let left = o.x + vp.min.x;
            painter.rect_filled(cell(o.x, top, size.x), 0.0, fixed_bg);
            for c in c0..c1 {
                let out = col_out(c);
                let color = if out { weak_c } else { text_c };
                text(cell(col_x(c), top, col_w(c)), &(c + 1).to_string(), color);
                painter.vline(col_x(c + 1), top..=top + ROW_H, (1.0, line_c));
            }
            painter.rect_filled(
                egui::Rect::from_min_size(egui::pos2(left, o.y), vec2(NUM_W, size.y)),
                0.0,
                fixed_bg,
            );
            for r in r0..r1 {
                let y = o.y + ROW_H * (r + 1) as f32;
                text(cell(left, y, NUM_W), &(r + 1).to_string(), weak_c);
                painter.hline(left..=left + NUM_W, y + ROW_H, (1.0, line_c));
            }
            painter.rect_filled(cell(left, top, NUM_W), 0.0, fixed_bg);
            painter.hline(o.x..=o.x + size.x, top + ROW_H, (1.0, line_c));
            painter.vline(left + NUM_W, o.y..=o.y + size.y, (1.0, line_c));
            // 指の下のセル（行番号 1 から, 列 0 から）。列番号の行の上は除く。
            // 左の行番号の上では列を None にする
            let at = |pos: egui::Pos2| {
                let r = ((pos.y - o.y) / ROW_H) as usize;
                let dx = pos.x - o.x - NUM_W;
                let c = (pos.x >= left + NUM_W)
                    .then(|| xs[..cols].partition_point(|&x| x <= dx).checked_sub(1))
                    .flatten();
                (pos.y >= top + ROW_H && (1..=rows).contains(&r)).then_some((r, c))
            };
            // 幅に収まらず切れている値は、指を置くと全体を出す
            if let Some((r, Some(c))) = resp.hover_pos().and_then(at)
                && let Some(s) = p.cells[r - 1].get(c)
                && char_width(s) > col_w(c)
            {
                resp.clone().on_hover_text(s);
            }
            if resp.clicked()
                && let Some((r, _)) = resp.interact_pointer_pos().and_then(at)
            {
                clicked = Some(r);
            }
        });
    clicked
}

/// 値を表示するのに要るおおよその幅（全角は 2 文字分）
fn char_width(s: &str) -> f32 {
    let units: usize = s
        .chars()
        .take(CELL_CHARS)
        .map(|c| if c.is_ascii() { 1 } else { 2 })
        .sum();
    units as f32 * CHAR_W + 10.0
}

/// 列ごとの左端の位置（最後に全体の幅）。幅は中身に合わせ、COL_MIN〜COL_MAX に収める
fn column_offsets(p: &Preview) -> Vec<f32> {
    let cols = p.cells.iter().map(Vec::len).max().unwrap_or(0);
    let mut widths = vec![COL_MIN; cols];
    for line in &p.cells {
        for (w, s) in widths.iter_mut().zip(line) {
            *w = w.max(char_width(s));
        }
    }
    let mut xs = Vec::with_capacity(cols + 1);
    let mut x = 0.0;
    xs.push(x);
    for w in widths {
        x += w.min(COL_MAX);
        xs.push(x);
    }
    xs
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
            format!(
                "{name}（{} 本の連番。行の指定は 1 本目だけに使い、2 本目からは自動）",
                d.files
            ),
            format!(
                "{name} ({} numbered files. Line settings apply to the first file; the rest are automatic)",
                d.files
            )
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
    let first_row = parse_count(&d.first_row).ok().flatten();
    let last_row = parse_count(&d.last_row).ok().flatten();
    let first_col = parse_count(&d.first_col).ok().flatten();
    let last_col = parse_count(&d.last_col).ok().flatten();
    let list_h = (ui.available_height() - 172.0).max(120.0);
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
            clicked = preview_table(
                ui,
                p,
                &d.xs,
                header,
                (first_row, last_row),
                (first_col, last_col),
            );
        });
    if let Some(n) = clicked {
        d.mode = HeaderMode::Line;
        d.header = n.to_string();
    }
    ui.add_space(4.0);
    if let Some(p) = &d.preview {
        let auto = match p.auto_data {
            Some(r) => {
                let head = match p.auto_header {
                    Some(h) => tr!(format!("見出し {h} 行目"), format!("header on line {h}")),
                    None => tr!("見出しなし", "no header").to_string(),
                };
                let n = p.columns();
                tr!(
                    format!("自動の判定：{head}、データ {r} 行目から、{n} 列"),
                    format!("Auto: {head}, data from line {r}, {n} columns")
                )
            }
            None => tr!("自動の判定：表が見つからない", "Auto: no table found").to_string(),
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
                ui.add(TextEdit::singleline(&mut d.first_row).desired_width(60.0));
                ui.label(tr!("行目から", "to"));
                ui.add(TextEdit::singleline(&mut d.last_row).desired_width(60.0));
                ui.label(tr!("行目まで", "(lines)"))
                    .on_hover_text(tr!(
                        "空欄なら、始めは見出しの次の数値の行から、終わりは最後まで",
                        "Empty: from the first numeric line after the header, to the end"
                    ));
            });
            ui.end_row();
            ui.label(tr!("読む列", "Columns"));
            ui.horizontal(|ui| {
                ui.add(TextEdit::singleline(&mut d.first_col).desired_width(60.0));
                ui.label(tr!("列目から", "to"));
                ui.add(TextEdit::singleline(&mut d.last_col).desired_width(60.0));
                ui.label(tr!("列目まで", "(columns)")).on_hover_text(tr!(
                    "空欄なら端まで。横軸の日付の列は、範囲の外にあっても横軸に使う",
                    "Empty: to the edge. The date column is used as the X axis even outside the range"
                ));
            });
            ui.end_row();
            ui.label(tr!("横軸", "X axis"));
            ui.horizontal(|ui| {
                ui.radio_value(&mut d.row_axis, false, tr!("自動（日付の列）", "Auto (date column)"))
                    .on_hover_text(tr!(
                        "左から最初の日付の列。なければ UNIX 時刻の列、どちらもなければ行番号",
                        "The first date column from the left, else a UNIX time column, else the row number"
                    ));
                ui.radio_value(&mut d.row_axis, true, tr!("行番号", "Row number"));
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
        let (first, last) = row.split_once('-').unwrap_or(("", row));
        ReadDlg {
            id: 0,
            files: 1,
            preview: None,
            xs: Vec::new(),
            mode,
            header: header.into(),
            first_row: first.into(),
            last_row: last.into(),
            first_col: String::new(),
            last_col: col.into(),
            row_axis: false,
        }
    }

    #[test]
    fn options_from_input() {
        let o = dlg(HeaderMode::Line, " 3 ", "10", "").options().unwrap();
        assert_eq!(
            o,
            ReadOptions {
                header: Some(3),
                first_row: None,
                last_row: Some(10),
                first_col: None,
                last_col: None,
                row_axis: false
            }
        );
        assert_eq!(
            dlg(HeaderMode::Auto, "x", "", "").options().unwrap(),
            ReadOptions::default()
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
        // 範囲の始めと終わり
        let o = dlg(HeaderMode::Auto, "", "20-30", "").options().unwrap();
        assert_eq!((o.first_row, o.last_row), (Some(20), Some(30)));
        assert!(dlg(HeaderMode::Auto, "", "30-20", "").options().is_err());
        assert!(dlg(HeaderMode::Line, "5", "4-", "").options().is_err());
    }
}
