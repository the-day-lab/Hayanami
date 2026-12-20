//! 近似線の窓（グラフの右クリックから開く）。近似した線はグラフの状態に持たせて描く

use super::app::App;
use super::state::Trend;
use super::theme;
use super::tools::{dialog, result_label};
use hayanami::core::fit::{FitKind, POLY_MAX, fit};
use hayanami::core::time::{format_timestamp_axis, format_timestamp_ms};
use hayanami::tr;

pub fn t_trend() -> &'static str {
    tr!("近似線", "Trend Line")
}

/// 近似したときの入力（種類, 表示中の範囲か, そのときの表示範囲, データの版）
type Applied = (FitKind, bool, Option<(f64, f64)>, u64);

/// 近似線の窓の入力
pub struct TrendDlg {
    gi: usize,
    /// 開いたときのグラフの線（ソースの id, 列）。グラフの線が変わったら窓を閉じる
    target: (u64, usize),
    kind: FitKind,
    /// 「多項式」を選んだときの次数（2〜POLY_MAX。直線や指数などを選んでも覚えておく）
    degree: usize,
    /// 表示中の範囲だけで近似する
    visible: bool,
    /// 最後に近似したときの入力と表示範囲（変わったら近似し直す）
    applied: Option<Applied>,
    message: Option<(bool, String)>,
    /// 「列として追加」の結果（近似の結果の下に出す）
    note: Option<(bool, String)>,
    /// 列として足すときの名前と、自動で付けた名前のままか（手で変えたら自動で上書きしない）
    name: String,
    name_auto: bool,
}

impl TrendDlg {
    /// 列の名前の初めの値（例：temp_2次、表示中の範囲なら temp_2次_09:02:00-09:05:00）
    fn auto_name(&self, column: &str, t: &Trend) -> String {
        let kind = match self.kind {
            FitKind::Poly(1) => tr!("直線", "linear").to_string(),
            FitKind::Poly(n) => tr!(format!("{n}次"), format!("poly{n}")),
            FitKind::Exp => tr!("指数", "exp").into(),
            FitKind::Log => tr!("対数", "log").into(),
            FitKind::Power => tr!("累乗", "pow").into(),
        };
        let mut name = format!("{column}_{kind}");
        if self.visible {
            // 行番号のデータは行の番号になる
            let at = |ms: f64| format_timestamp_axis(ms, "%H:%M:%S");
            name += &format!("_{}-{}", at(t.span.0), at(t.span.1));
        }
        name
    }

    /// 同じ近似を列として足すときの式。range は最初の行からの秒（表示中の範囲で近似したとき）
    fn formula(&self, column: &str, range: Option<(f64, f64)>) -> String {
        let tail = range.map_or(String::new(), |(a, b)| format!(", {a}, {b}"));
        match self.kind {
            FitKind::Poly(n) => format!("fit([{column}], {n}{tail})"),
            k => format!("{}([{column}]{tail})", k.function()),
        }
    }
}

impl App {
    /// グラフ gi に近似線を重ねられるか（自分の線があり、XY 表示でない）。重ねられるなら（ソースの id, 列, データの版）
    fn trend_target(&self, gi: usize) -> Option<(u64, usize, u64)> {
        let g = self.graphs.get(gi).filter(|_| gi < self.graph_count)?;
        let s = self.sources.get(g.src?).filter(|_| g.x_col.is_none())?;
        Some((s.id, g.col?, s.rev))
    }

    pub(super) fn can_trend(&self, gi: usize) -> bool {
        self.trend_target(gi).is_some()
    }

    /// 近似線の窓を開く（開いたままメイン画面を操作できる）。もう近似線があれば、その種類から始める
    pub(super) fn open_trend(&mut self, gi: usize) {
        let Some((id, col, _)) = self.trend_target(gi) else {
            return;
        };
        let kind = self.graphs[gi]
            .trend
            .as_ref()
            .map_or(FitKind::Poly(1), |t| t.fit.kind);
        let degree = match kind {
            FitKind::Poly(n) if n >= 2 => n,
            _ => 2,
        };
        self.trend = Some(TrendDlg {
            gi,
            target: (id, col),
            kind,
            degree,
            visible: false,
            applied: None,
            message: None,
            note: None,
            name: String::new(),
            name_auto: true,
        });
    }

    /// 入力どおりに近似して、グラフの近似線を置き換える
    fn apply_trend(&mut self, s: &mut TrendDlg) {
        let g = &self.graphs[s.gi];
        let Some((src, col)) = g.src.zip(g.col) else {
            return;
        };
        let Some((d, rev)) = self
            .sources
            .get(src)
            .and_then(|x| Some((x.data.clone()?, (x.id, col, x.rev))))
        else {
            return;
        };
        let range = if s.visible {
            self.draw_state().axis_range(s.gi)
        } else {
            d.first_ts().zip(d.last_ts())
        };
        let (lo, hi) = range.map_or((0, 0), |(a, b)| (d.lower_bound(a), d.upper_bound(b)));
        let result = (lo < hi).then(|| {
            // x は演算列の fit と同じく最初の行からの秒（表示中の範囲でも、列として足したものと同じ式になる）
            let origin = d.ts[0];
            let xs: Vec<f64> = d.ts[lo..hi].iter().map(|t| (t - origin) / 1000.0).collect();
            fit(&xs, &d.cols[col][lo..hi], s.kind).map(|f| Trend {
                line: rev,
                origin,
                span: (d.ts[lo], d.ts[hi - 1]),
                fit: f,
            })
        });
        let unit = if d.is_row_axis() {
            tr!("行", "rows")
        } else {
            tr!("秒", "s")
        };
        s.note = None;
        s.message = Some(match result.flatten() {
            Some(t) => {
                let mut text = tr!(
                    format!(
                        "{}\nR^2 = {}　x は {} からの経過（{unit}）",
                        t.fit.equation(),
                        t.fit.r2_text(),
                        format_timestamp_ms(t.origin)
                    ),
                    format!(
                        "{}\nR^2 = {}   x is the time from {} ({unit})",
                        t.fit.equation(),
                        t.fit.r2_text(),
                        format_timestamp_ms(t.origin)
                    )
                );
                if t.fit.skipped > 0 {
                    text += &tr!(
                        format!(
                            "\n{} 点を使い、値なし・0 以下の {} 点は使っていません。",
                            t.fit.used, t.fit.skipped
                        ),
                        format!(
                            "\nUsed {} points; {} without a value or not positive were left out.",
                            t.fit.used, t.fit.skipped
                        )
                    );
                }
                self.graphs[s.gi].trend = Some(t);
                (true, text)
            }
            None => {
                self.graphs[s.gi].trend = None;
                (
                    false,
                    tr!(
                        "近似できません。値のある点が足りないか、指数・対数・累乗で使える正の値がありません。",
                        "Cannot fit: too few points with values, or no positive values for this type."
                    )
                    .into(),
                )
            }
        });
    }

    pub(super) fn trend_ui(&mut self, ctx: &egui::Context, s: &mut TrendDlg) -> bool {
        // グラフの線が開いたときと変わった（ビューの切り替え・グラフの削除・取り消しなど）ら閉じる
        let Some((_, _, rev)) = self.trend_target(s.gi).filter(|t| (t.0, t.1) == s.target) else {
            return false;
        };
        // 表示中の範囲で近似するときは、拡大・移動するたびに引き直す。データが変わっても引き直す
        let view = s
            .visible
            .then(|| self.draw_state().axis_range(s.gi))
            .flatten();
        let want = (s.kind, s.visible, view, rev);
        if s.applied != Some(want) {
            s.applied = Some(want);
            self.apply_trend(s);
        }
        dialog(ctx, "trend", t_trend(), (460.0, 225.0), |ui| {
            let g = &self.graphs[s.gi];
            let column = g
                .src
                .zip(g.col)
                .and_then(|(src, col)| {
                    Some(
                        self.sources
                            .get(src)?
                            .data
                            .as_ref()?
                            .names
                            .get(col)?
                            .clone(),
                    )
                })
                .unwrap_or_default();
            ui.label(tr!(
                format!("グラフ{}  {column}", s.gi + 1),
                format!("Graph {}  {column}", s.gi + 1)
            ));
            if s.name_auto
                && let Some(t) = self.graphs[s.gi].trend.as_ref()
            {
                s.name = s.auto_name(&column, t);
            }
            ui.add_space(4.0);
            egui::Grid::new("trend_inputs")
                .num_columns(2)
                .show(ui, |ui| {
                    ui.label(tr!("種類", "Type"));
                    ui.horizontal(|ui| {
                        ui.radio_value(&mut s.kind, FitKind::Poly(1), tr!("直線", "Linear"));
                        let poly = matches!(s.kind, FitKind::Poly(n) if n >= 2);
                        if ui.radio(poly, tr!("多項式", "Polynomial")).clicked() {
                            s.kind = FitKind::Poly(s.degree);
                        }
                        ui.add_enabled_ui(poly, |ui| {
                            egui::ComboBox::from_id_salt("trend_degree")
                                .width(70.0)
                                .selected_text(tr!(
                                    format!("{} 次", s.degree),
                                    format!("{}", s.degree)
                                ))
                                .show_ui(ui, |ui| {
                                    for n in 2..=POLY_MAX {
                                        let label = tr!(format!("{n} 次"), format!("{n}"));
                                        if ui.selectable_value(&mut s.degree, n, label).clicked() {
                                            s.kind = FitKind::Poly(n);
                                        }
                                    }
                                });
                        });
                        ui.radio_value(&mut s.kind, FitKind::Exp, tr!("指数", "Exponential"));
                        ui.radio_value(&mut s.kind, FitKind::Log, tr!("対数", "Logarithmic"));
                        ui.radio_value(&mut s.kind, FitKind::Power, tr!("累乗", "Power"));
                    });
                    ui.end_row();
                    ui.label(tr!("範囲", "Range"));
                    ui.horizontal(|ui| {
                        ui.radio_value(&mut s.visible, false, tr!("データ全体", "All data"));
                        ui.radio_value(&mut s.visible, true, tr!("表示中の範囲", "Visible range"));
                    });
                    ui.end_row();
                    ui.label(tr!("列の名前", "Column name"));
                    let edit = ui
                        .add(
                            egui::TextEdit::singleline(&mut s.name)
                                .desired_width(ui.available_width()),
                        )
                        .on_hover_text(tr!(
                            "「列として追加」で付ける名前。空にすると自動の名前に戻る",
                            "Name for \"Add as Column\". Empty it to go back to the automatic name"
                        ));
                    if edit.changed() {
                        s.name_auto = s.name.trim().is_empty();
                    }
                    ui.end_row();
                });
            ui.add_space(6.0);
            result_label(ui, &s.message, theme::trend());
            result_label(ui, &s.note, theme::trend());
            ui.add_space(8.0);
            let mut keep = true;
            ui.horizontal(|ui| {
                let has = self.graphs[s.gi].trend.is_some();
                let add = ui
                    .add_enabled(has, egui::Button::new(tr!("列として追加", "Add as Column")))
                    .on_hover_text(tr!(
                        "同じ近似を演算列（fit など）として足す。\n表示中の範囲で近似したときは、範囲の外の行は値なし",
                        "Adds the same fit as a calculated column (fit etc.).\nWith \"Visible range\", rows outside it have no value"
                    ));
                if add.clicked()
                    && let Some(t) = self.graphs[s.gi].trend.clone()
                    && let Some(src) = self.graphs[s.gi].src
                {
                    // 表示中の範囲なら、近似に使った区間を「最初の行からの秒」で式に入れる
                    let secs = |ms: f64| (ms - t.origin) / 1000.0;
                    let range = s.visible.then(|| (secs(t.span.0), secs(t.span.1)));
                    let name = match s.name.trim() {
                        "" => s.auto_name(&column, &t),
                        name => name.to_string(),
                    };
                    s.note = Some(match self.add_derived(src, &name, &s.formula(&column, range)) {
                        Ok(added) => (
                            true,
                            tr!(
                                format!("列「{added}」を追加しました（左の列一覧に出ます）。"),
                                format!("Added column \"{added}\" (see the column list).")
                            ),
                        ),
                        Err(e) => (false, e),
                    });
                }
                if ui.button(tr!("線を消す", "Remove Line")).clicked() {
                    self.graphs[s.gi].trend = None;
                    keep = false;
                }
                if ui.button(tr!("閉じる", "Close")).clicked() {
                    keep = false;
                }
            });
            keep
        })
    }
}
