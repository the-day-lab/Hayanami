//! 表示範囲の履歴（戻る・進む）。
//!
//! 毎フレーム今の表示範囲を見て、動きが SETTLE だけ止まったら 1 手として記録する。
//! ホイールを続けて回したズームや、ドラッグ中の細かな動きは 1 手にまとまる。

use std::time::{Duration, Instant};

/// グラフごとの表示範囲（view_min, view_max）
pub type Views = Vec<(f64, f64)>;

/// 動きが止まってから 1 手と見なすまでの時間
pub const SETTLE: Duration = Duration::from_millis(400);
/// 戻れる手数
const MAX_STEPS: usize = 50;

#[derive(Default)]
pub struct ViewHistory {
    back: Vec<Views>,
    forward: Vec<Views>,
    /// 最後に記録した（または戻る・進むで移った）表示範囲
    stable: Option<Views>,
    /// 記録する前の、最後に見た表示範囲と、それに変わった時刻
    seen: Option<(Views, Instant)>,
}

impl ViewHistory {
    /// 毎フレーム呼ぶ。busy（ドラッグ中など）の間は記録しない。
    /// 記録を待っているときは、次に見直すまでの時間を返す（その時間後に描き直してもらう）
    pub fn observe(&mut self, cur: &Views, busy: bool, now: Instant) -> Option<Duration> {
        let Some(stable) = &self.stable else {
            self.stable = Some(cur.clone());
            return None;
        };
        if stable == cur {
            self.seen = None;
            return None;
        }
        let changed_at = match &self.seen {
            Some((v, at)) if v == cur => *at,
            _ => {
                self.seen = Some((cur.clone(), now));
                now
            }
        };
        let waited = now.saturating_duration_since(changed_at);
        if busy || waited < SETTLE {
            return Some(SETTLE.saturating_sub(waited).max(Duration::from_millis(50)));
        }
        let old = self.stable.replace(cur.clone()).unwrap_or_default();
        self.back.push(old);
        if self.back.len() > MAX_STEPS {
            self.back.remove(0);
        }
        self.forward.clear();
        self.seen = None;
        None
    }

    /// 1 手戻る。移る先の表示範囲を返す（戻れなければ None）
    pub fn back(&mut self, cur: &Views) -> Option<Views> {
        let stable = self.stable.clone()?;
        self.seen = None;
        if *cur != stable {
            // まだ記録していない動きは、それを取り消す（記録済みの位置へ戻る）
            self.forward = vec![cur.clone()];
            return Some(stable);
        }
        let prev = self.back.pop()?;
        self.forward.push(stable);
        self.stable = Some(prev.clone());
        Some(prev)
    }

    /// 1 手進む。移る先の表示範囲を返す（進めなければ None）
    pub fn forward(&mut self, cur: &Views) -> Option<Views> {
        let stable = self.stable.clone()?;
        // 戻ったあとに動かしたら、進む先は無い
        if *cur != stable {
            return None;
        }
        let next = self.forward.pop()?;
        self.back.push(stable);
        self.stable = Some(next.clone());
        self.seen = None;
        Some(next)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn v(a: f64) -> Views {
        vec![(a, a + 10.0)]
    }

    /// 動かして、止まってから記録されるまで待つ
    fn settle(h: &mut ViewHistory, cur: &Views, t: &mut Instant) {
        h.observe(cur, false, *t);
        *t += SETTLE;
        assert_eq!(h.observe(cur, false, *t), None);
    }

    #[test]
    fn back_and_forward_walk_the_settled_steps() {
        let mut h = ViewHistory::default();
        let mut t = Instant::now();
        h.observe(&v(0.0), false, t);
        settle(&mut h, &v(1.0), &mut t);
        settle(&mut h, &v(2.0), &mut t);
        assert_eq!(h.back(&v(2.0)), Some(v(1.0)));
        assert_eq!(h.back(&v(1.0)), Some(v(0.0)));
        assert_eq!(h.back(&v(0.0)), None);
        assert_eq!(h.forward(&v(0.0)), Some(v(1.0)));
        assert_eq!(h.forward(&v(1.0)), Some(v(2.0)));
        assert_eq!(h.forward(&v(2.0)), None);
    }

    #[test]
    fn quick_moves_count_as_one_step_and_busy_waits() {
        let mut h = ViewHistory::default();
        let mut t = Instant::now();
        h.observe(&v(0.0), false, t);
        // ホイールを続けて回す（止まる前に次が来る）
        for a in 1..5 {
            t += Duration::from_millis(100);
            assert!(h.observe(&v(f64::from(a)), false, t).is_some());
        }
        // ドラッグ中は止まっていても記録しない
        t += SETTLE * 2;
        assert!(h.observe(&v(4.0), true, t).is_some());
        assert_eq!(h.observe(&v(4.0), false, t), None);
        assert_eq!(h.back(&v(4.0)), Some(v(0.0)));
    }

    #[test]
    fn back_before_settling_undoes_the_pending_move() {
        let mut h = ViewHistory::default();
        let mut t = Instant::now();
        h.observe(&v(0.0), false, t);
        settle(&mut h, &v(1.0), &mut t);
        h.observe(&v(5.0), false, t);
        assert_eq!(h.back(&v(5.0)), Some(v(1.0)));
        assert_eq!(h.forward(&v(1.0)), Some(v(5.0)));
    }

    #[test]
    fn a_new_move_after_going_back_drops_the_forward_steps() {
        let mut h = ViewHistory::default();
        let mut t = Instant::now();
        h.observe(&v(0.0), false, t);
        settle(&mut h, &v(1.0), &mut t);
        assert_eq!(h.back(&v(1.0)), Some(v(0.0)));
        settle(&mut h, &v(7.0), &mut t);
        assert_eq!(h.forward(&v(7.0)), None);
        assert_eq!(h.back(&v(7.0)), Some(v(0.0)));
    }
}
