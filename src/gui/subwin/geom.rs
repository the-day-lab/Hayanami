//! 散布図まわりの座標計算と線の描画（範囲の余白・拡大・枠での切り取り・画像への線）。

use egui::Color32;

/// 範囲の上下に 5% の余白を足す
pub(super) fn pad_range((lo, hi): (f64, f64)) -> (f64, f64) {
    let mut span = hi - lo;
    if span <= 0.0 {
        span = if hi.abs() > 0.0 { hi.abs() } else { 1.0 };
    }
    (lo - span * 0.05, hi + span * 0.05)
}

/// 範囲 (a, b) を、下端から ratio の位置を動かさずに factor 倍にする。
/// 全体の幅に対して細かすぎる・広すぎる範囲になるときは変えない
pub(super) fn zoom_range(
    (a, b): (f64, f64),
    ratio: f64,
    factor: f64,
    full: (f64, f64),
) -> (f64, f64) {
    let anchor = a + ratio * (b - a);
    let span = (b - a) * factor;
    let whole = full.1 - full.0;
    // 軸の数字が区別できる細かさまで
    let min = (whole * 1e-6).max(a.abs().max(b.abs()) * 1e-12);
    if span < min || span > whole * 20.0 {
        return (a, b);
    }
    let lo = anchor - ratio * span;
    (lo, lo + span)
}

/// 線分のうち、幅 w・高さ h の枠に入る部分（入らなければ None）
pub(super) fn clip_segment(
    p: (f64, f64),
    q: (f64, f64),
    w: f64,
    h: f64,
) -> Option<((f64, f64), (f64, f64))> {
    let (dx, dy) = (q.0 - p.0, q.1 - p.1);
    let (mut t0, mut t1) = (0.0f64, 1.0f64);
    for (d, room) in [(-dx, p.0), (dx, w - p.0), (-dy, p.1), (dy, h - p.1)] {
        if d == 0.0 {
            if room < 0.0 {
                return None;
            }
            continue;
        }
        let t = room / d;
        if d < 0.0 {
            t0 = t0.max(t);
        } else {
            t1 = t1.min(t);
        }
        if t0 > t1 {
            return None;
        }
    }
    let at = |t: f64| (p.0 + dx * t, p.1 + dy * t);
    Some((at(t0), at(t1)))
}

/// 画像に 1px の線を打つ（両端は画像の中）
pub(super) fn draw_line(img: &mut egui::ColorImage, p: (f64, f64), q: (f64, f64), color: Color32) {
    let [w, h] = img.size;
    let steps = (q.0 - p.0).abs().max((q.1 - p.1).abs()).ceil().max(1.0) as usize;
    for i in 0..=steps {
        let t = i as f64 / steps as f64;
        let x = (p.0 + (q.0 - p.0) * t) as usize;
        let y = (p.1 + (q.1 - p.1) * t) as usize;
        if x < w && y < h {
            img.pixels[y * w + x] = color;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn segments_are_cut_at_the_plot_edges() {
        let clip = |p, q| clip_segment(p, q, 100.0, 50.0);
        assert_eq!(
            clip((-100.0, 25.0), (200.0, 25.0)),
            Some(((0.0, 25.0), (100.0, 25.0)))
        );
        assert_eq!(
            clip((10.0, 10.0), (20.0, 20.0)),
            Some(((10.0, 10.0), (20.0, 20.0)))
        );
        assert_eq!(clip((-10.0, -10.0), (-5.0, 80.0)), None);
    }

    #[test]
    fn zoom_keeps_the_pointed_value_and_stops_at_limits() {
        let full = (0.0, 100.0);
        assert_eq!(zoom_range(full, 0.25, 0.8, full), (5.0, 85.0));
        let mut r = full;
        for _ in 0..500 {
            r = zoom_range(r, 0.3, 0.8, full);
            assert!(r.1 > r.0, "{r:?}");
        }
        for _ in 0..500 {
            r = zoom_range(r, 0.3, 1.25, full);
        }
        assert!(r.1 - r.0 <= 2000.0);
    }
}
