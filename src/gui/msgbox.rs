//! メッセージ（Win32 の MessageBox の代わり。題名バーで動かせる egui の別窓で出す）
//!
//! MessageBox と違って呼んだ場所で止まらないので、出したい内容をアプリ共通の順番待ちの列に積み、
//! 毎フレームの最後に `show` が先頭の 1 つを描く。どこからでも積めるよう、列はプロセスで 1 つだけ持つ。
//! 答えを使う問い合わせ（はい・いいえ等）は `ask` に名札を付けて積み、答えが出たフレーム以降に
//! `take_answer` で受け取って続きを行う。
//!
#![allow(dead_code)]

use std::collections::VecDeque;
use std::sync::{Mutex, MutexGuard};

use egui::{
    Align2, Button, Color32, FontId, Frame, Key, Painter, Rect, Shape, Stroke, TextStyle,
    ViewportBuilder, ViewportCommand, ViewportId, pos2, vec2,
};

/// アイコン（MessageBox の MB_ICON* と同じ意味）
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Icon {
    Info,
    Warn,
    Error,
    Question,
}

/// ボタンの組（MB_OK・MB_YESNO・MB_YESNOCANCEL）
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Buttons {
    Ok,
    YesNo,
    YesNoCancel,
}

/// 押されたボタン（IDOK・IDYES・IDNO・IDCANCEL）
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Answer {
    Ok,
    Yes,
    No,
    Cancel,
}

struct Msg {
    title: String,
    text: String,
    icon: Icon,
    buttons: Buttons,
    /// 答えを受け取るときの名札（ただのお知らせは None）
    tag: Option<&'static str>,
}

struct State {
    queue: VecDeque<Msg>,
    answers: Vec<(&'static str, Answer)>,
    /// 次に描くとき前面に出す（新しいメッセージ・メイン画面が押されたとき）
    focus: bool,
}

static STATE: Mutex<State> = Mutex::new(State {
    queue: VecDeque::new(),
    answers: Vec::new(),
    focus: false,
});

fn lock() -> MutexGuard<'static, State> {
    STATE.lock().unwrap_or_else(|e| e.into_inner())
}

/// お知らせ（OK だけ）を積む
pub fn push(title: &str, text: &str, icon: Icon) {
    push_msg(title, text, icon, Buttons::Ok, None);
}

/// 答えを使う問い合わせを積む。答えは `take_answer(tag)` で受け取る
pub fn ask(tag: &'static str, title: &str, text: &str, icon: Icon, buttons: Buttons) {
    push_msg(title, text, icon, buttons, Some(tag));
}

fn push_msg(title: &str, text: &str, icon: Icon, buttons: Buttons, tag: Option<&'static str>) {
    let mut s = lock();
    s.queue.push_back(Msg {
        title: title.to_string(),
        text: text.to_string(),
        icon,
        buttons,
        tag,
    });
    s.focus = true;
}

/// tag の問い合わせの答え（まだ答えが無ければ None）
pub fn take_answer(tag: &'static str) -> Option<Answer> {
    let mut s = lock();
    let i = s.answers.iter().position(|(t, _)| *t == tag)?;
    Some(s.answers.remove(i).1)
}

/// tag の問い合わせが答え待ちか（同じ問い合わせを重ねて積まないため）
pub fn is_asking(tag: &'static str) -> bool {
    lock().queue.iter().any(|m| m.tag == Some(tag))
}

/// メッセージを表示中か（表示中はメイン画面を操作できなくする）
pub fn is_open() -> bool {
    !lock().queue.is_empty()
}

/// 表示中のメッセージの題名（窓を題名で見分けて、持ち主・無効化を設定するため）
pub fn current_title() -> Option<String> {
    lock().queue.front().map(|m| m.title.clone())
}

/// 表示中のメッセージを前面に出し直す（MessageBox と同じく、メイン画面を押しても裏に回らないように）
pub fn refocus() {
    let mut s = lock();
    s.focus = !s.queue.is_empty();
}

/// メッセージ本文の最大幅（これより長い行は折り返す）
const MAX_TEXT_WIDTH: f32 = 420.0;
/// 白い部分の上下の余白・左右の余白・アイコンの大きさ・アイコンと本文の間
const PAD_Y: f32 = 20.0;
const PAD_LEFT: f32 = 16.0;
const PAD_RIGHT: f32 = 24.0;
const ICON: f32 = 32.0;
const ICON_GAP: f32 = 12.0;
/// 下の灰色の帯の高さとボタンの大きさ
const BAR_H: f32 = 46.0;
const BTN_W: f32 = 88.0;
const BTN_H: f32 = 26.0;
/// 下の帯の色（Windows のボタン面の色）
const BAR_COLOR: Color32 = Color32::from_rgb(0xF0, 0xF0, 0xF0);

/// 先頭のメッセージを別窓で出す（毎フレーム、メイン画面を描いた最後に呼ぶ）。
/// 開くときはメイン画面の中央。Enter は OK／はい、Esc・閉じるボタンは OK／いいえ／キャンセル
pub fn show(ctx: &egui::Context) {
    let (title, text, icon, buttons, focus) = {
        let s = lock();
        let Some(m) = s.queue.front() else {
            return;
        };
        (m.title.clone(), m.text.clone(), m.icon, m.buttons, s.focus)
    };
    let font = TextStyle::Body.resolve(&ctx.global_style());
    let galley = ctx.fonts_mut(|f| f.layout(text, font, Color32::BLACK, MAX_TEXT_WIDTH));
    let tsize = galley.size();
    let body_h = tsize.y.max(ICON);
    let n_btn = match buttons {
        Buttons::Ok => 1.0,
        Buttons::YesNo => 2.0,
        Buttons::YesNoCancel => 3.0,
    };
    let w = (PAD_LEFT + ICON + ICON_GAP + tsize.x + PAD_RIGHT)
        .max(260.0)
        .max(n_btn * (BTN_W + 8.0) + 16.0);
    let h = PAD_Y * 2.0 + body_h + BAR_H;

    let id = ViewportId::from_hash_of("message_box");
    let exists = ctx.input(|i| i.raw.viewports.contains_key(&id));
    // 窓ができる前（最初の 1 回は隠している）に前面化を送っても空振りするので、できてから送る
    let focus = exists && focus;
    if focus {
        lock().focus = false;
    }
    let builder = builder(ctx, exists, &title, w, h);
    let (esc, ids): (Answer, &[(&str, Answer)]) = match buttons {
        Buttons::Ok => (Answer::Ok, &[("OK", Answer::Ok)]),
        Buttons::YesNo => (Answer::No, &[("はい", Answer::Yes), ("いいえ", Answer::No)]),
        Buttons::YesNoCancel => (
            Answer::Cancel,
            &[
                ("はい", Answer::Yes),
                ("いいえ", Answer::No),
                ("キャンセル", Answer::Cancel),
            ],
        ),
    };
    let enter = ids[0].1;
    let mut answer: Option<Answer> = None;
    ctx.show_viewport_immediate(id, builder, |ui, _| {
        if focus {
            ui.ctx().send_viewport_cmd(ViewportCommand::Focus);
        }
        ui.input_mut(|i| {
            if i.viewport().close_requested() {
                answer = Some(esc);
            } else if i.consume_key(egui::Modifiers::NONE, Key::Enter) {
                answer = Some(enter);
            } else if i.consume_key(egui::Modifiers::NONE, Key::Escape) {
                answer = Some(esc);
            }
        });
        egui::CentralPanel::default()
            .frame(Frame::NONE.fill(Color32::WHITE))
            .show(ui, |ui| {
                let o = ui.max_rect().min;
                let p = ui.painter();
                // 本文が 1 行ならアイコンの中央にそろえる
                let icon_rect =
                    Rect::from_min_size(pos2(o.x + PAD_LEFT, o.y + PAD_Y), vec2(ICON, ICON));
                paint_icon(p, icon_rect, icon);
                let ty = o.y + PAD_Y + ((ICON - tsize.y) / 2.0).max(0.0);
                p.galley(
                    pos2(icon_rect.right() + ICON_GAP, ty),
                    galley.clone(),
                    Color32::BLACK,
                );
                // 下の灰色の帯とボタン（右寄せ）
                let bar = Rect::from_min_max(pos2(o.x, o.y + h - BAR_H), pos2(o.x + w, o.y + h));
                p.rect_filled(bar, 0.0, BAR_COLOR);
                let by = bar.center().y - BTN_H / 2.0;
                let mut x = bar.right() - 12.0 - BTN_W * n_btn - 8.0 * (n_btn - 1.0);
                for (label, a) in ids {
                    let r = Rect::from_min_size(pos2(x, by), vec2(BTN_W, BTN_H));
                    if ui.put(r, Button::new(*label)).clicked() {
                        answer = Some(*a);
                    }
                    x += BTN_W + 8.0;
                }
            });
    });
    let Some(a) = answer else {
        return;
    };
    let mut s = lock();
    if let Some(m) = s.queue.pop_front()
        && let Some(tag) = m.tag
    {
        s.answers.push((tag, a));
    }
    // 次のメッセージがあれば、それも前面に出す
    s.focus = !s.queue.is_empty();
    ctx.request_repaint();
}

/// 別窓の設定（アイコン付き・大きさ固定・開くときメイン画面の中央）。
/// 開いた最初の 1 回は隠したまま描き、次の回で見せる（中身を描く前の窓が一瞬出てちらつくため）。
/// 位置は作るときだけ渡す（毎回渡すと、メイン画面を動かしたとき別窓までついてくる）
fn builder(ctx: &egui::Context, exists: bool, title: &str, w: f32, h: f32) -> ViewportBuilder {
    if !exists {
        ctx.request_repaint();
    }
    let mut b = ViewportBuilder::default()
        .with_title(title)
        .with_inner_size([w, h])
        .with_visible(exists)
        .with_resizable(false)
        .with_minimize_button(false)
        .with_maximize_button(false);
    if let Some(icon) = super::icon::app_icon() {
        b = b.with_icon(icon);
    }
    if !exists && let Some(outer) = ctx.input(|i| i.viewport().outer_rect) {
        let c = outer.center();
        b = b.with_position([(c.x - w / 2.0).max(0.0), (c.y - h / 2.0).max(0.0)]);
    }
    b
}

/// MessageBox と同じ意味のアイコン（情報＝青い丸に i、警告＝黄色の三角に !、エラー＝赤い丸に ×、問い合わせ＝青い丸に ?）
fn paint_icon(p: &Painter, rect: Rect, icon: Icon) {
    let c = rect.center();
    let font = FontId::proportional(20.0);
    let blue = Color32::from_rgb(0x00, 0x67, 0xC0);
    match icon {
        Icon::Info => {
            p.circle_filled(c, 15.0, blue);
            p.text(c, Align2::CENTER_CENTER, "i", font, Color32::WHITE);
        }
        Icon::Question => {
            p.circle_filled(c, 15.0, blue);
            p.text(c, Align2::CENTER_CENTER, "?", font, Color32::WHITE);
        }
        Icon::Warn => {
            let pts = vec![
                pos2(c.x, rect.top() + 1.0),
                pos2(rect.right() - 1.0, rect.bottom() - 2.0),
                pos2(rect.left() + 1.0, rect.bottom() - 2.0),
            ];
            p.add(Shape::convex_polygon(
                pts,
                Color32::from_rgb(0xFF, 0xC8, 0x3D),
                Stroke::new(1.0, Color32::from_rgb(0xC8, 0x8A, 0x00)),
            ));
            p.text(
                pos2(c.x, c.y + 3.0),
                Align2::CENTER_CENTER,
                "!",
                font,
                Color32::BLACK,
            );
        }
        Icon::Error => {
            p.circle_filled(c, 15.0, Color32::from_rgb(0xC4, 0x2B, 0x1C));
            p.text(c, Align2::CENTER_CENTER, "×", font, Color32::WHITE);
        }
    }
}
