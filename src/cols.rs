//! How wide a table's columns get and how high its rows: numbers only, and shared out the way
//! Chromium does it, so a newsletter's columns are where they are in a browser.
//! (https://www.w3.org/TR/css-tables-3/#width-distribution-algorithm; the standard says little
//! about cells over several columns, and nothing about rows.)

/// What a cell asks for, or a whole column.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Col {
    /// as narrow as what's in it gets
    pub min: f32,
    /// as wide as it would like to be
    pub max: f32,
    pub pct: Option<f32>,
    /// `table-layout: fixed`: the padding and frame a percentage doesn't count
    pub side: f32,
    /// `max` is what it says itself
    pub fixed: bool,
    /// a cell begins in it: a column that only wide cells reach over takes no room
    pub real: bool,
}

impl Col {
    /// What a column needs with one more cell in it.
    pub fn add(&mut self, c: &Col) {
        self.real = true;
        self.min = self.min.max(c.min);
        // a given width counts over what other cells would like
        self.max = match (self.fixed, c.fixed) {
            (true, false) => self.max,
            (false, true) => c.max,
            _ => self.max.max(c.max),
        }
        .max(self.min);
        self.fixed |= c.fixed;
        self.side = self.side.max(c.side);
        self.pct = match (self.pct, c.pct) {
            (Some(a), Some(b)) => Some(a.max(b)),
            (a, b) => a.or(b),
        };
    }

    /// As wide as its percentage makes it.
    fn part(&self, room: f32) -> Option<f32> {
        self.pct.map(|p| self.min.max(room * p / 100.0))
    }
}

fn sum(v: &[f32]) -> f32 {
    v.iter().sum()
}

/// Shares `extra` among some columns, in proportion to `by`, or evenly if that's nothing.
fn hand_out(out: &mut [f32], who: &[usize], extra: f32, by: impl Fn(usize) -> f32) {
    let total: f32 = who.iter().map(|i| by(*i)).sum();
    for i in who {
        out[*i] += if total > 0.0 { extra * by(*i) / total } else { extra / who.len() as f32 };
    }
}

/// How wide each column gets when they share `room`. `grow`: also those that say how wide they
/// are can get wider than that.
pub fn spread(cols: &[Col], room: f32, grow: bool) -> Vec<f32> {
    let of = |f: &dyn Fn(&Col) -> f32| -> Vec<f32> { cols.iter().map(|c| if c.real { f(c) } else { 0.0 }).collect() };
    // ever more generous ways to share it; the answer lies between two of them
    let steps = [
        of(&|c| c.min),
        of(&|c| c.part(room).unwrap_or(c.min)),
        of(&|c| c.part(room).unwrap_or(if c.fixed { c.max } else { c.min })),
        of(&|c| c.part(room).unwrap_or(c.max)),
    ];
    if sum(&steps[0]) >= room {
        return steps[0].clone();
    }
    for s in steps.windows(2) {
        let (a, b) = (sum(&s[0]), sum(&s[1]));
        if b >= room {
            let k = (room - a) / (b - a);
            return s[0].iter().zip(&s[1]).map(|(x, y)| x + (y - x) * k).collect();
        }
    }
    // room to spare: to the columns that say nothing, else to those with a width, else to all
    let mut out = steps[3].clone();
    let extra = room - sum(&out);
    let who = |f: &dyn Fn(&Col) -> bool| -> Vec<usize> { (0..cols.len()).filter(|i| cols[*i].real && f(&cols[*i])).collect() };
    let (auto, fixed, pct) = (who(&|c| c.pct.is_none() && !c.fixed), who(&|c| c.pct.is_none() && c.fixed), who(&|c| c.pct.is_some()));
    if !auto.is_empty() {
        hand_out(&mut out, &auto, extra, |i| cols[i].max);
    } else if !fixed.is_empty() && grow {
        hand_out(&mut out, &fixed, extra, |i| cols[i].max);
    } else if !pct.is_empty() {
        hand_out(&mut out, &pct, extra, |i| cols[i].pct.unwrap_or(0.0));
    }
    out
}

/// What a cell over all of `cols` asks for is shared among them. `gap`: the room between two.
pub fn span(cols: &mut [Col], cell: &Col, gap: f32) {
    let real: Vec<usize> = (0..cols.len()).filter(|i| cols[*i].real).collect();
    let gaps = gap * (real.len().max(1) - 1) as f32;
    let (min, max) = ((cell.min - gaps).max(0.0), (cell.max - gaps).max(0.0));
    if let Some(p) = cell.pct {
        let spare = p - real.iter().filter_map(|i| cols[*i].pct).sum::<f32>();
        let free: Vec<usize> = real.iter().copied().filter(|i| cols[*i].pct.is_none()).collect();
        if spare > 0.0 && !free.is_empty() {
            let mut out = vec![0.0; cols.len()];
            hand_out(&mut out, &free, spare, |i| cols[i].max);
            for i in free {
                cols[i].pct = Some(out[i]);
            }
        }
    }
    for (i, w) in spread(cols, min, true).into_iter().enumerate() {
        cols[i].min = cols[i].min.max(w);
    }
    for (i, w) in spread(cols, max, cell.fixed).into_iter().enumerate() {
        cols[i].max = cols[i].max.max(cols[i].min).max(w);
    }
}

/// The same for `table-layout: fixed`: every column gets as much.
pub fn span_fixed(cols: &mut [Col], cell: &Col, gap: f32) {
    let n = cols.len() as f32;
    let max = ((cell.max - gap * (n - 1.0)) / n).max(0.0);
    for c in cols {
        if !c.fixed && c.pct.is_none() {
            (c.fixed, c.max, c.pct) = (cell.fixed, max, cell.pct.map(|p| p / n));
        }
    }
}

/// `table-layout: fixed`: what's in the cells doesn't matter. `fill`: the columns get as wide as
/// the table, also if all of them say how wide they are.
pub fn spread_fixed(cols: &[Col], room: f32, fill: bool) -> Vec<f32> {
    let pct = |c: &Col| c.pct.map(|p| room * p / 100.0 + c.side);
    let px = |c: &Col| (c.pct.is_none() && c.fixed && c.max > 0.0).then_some(c.max);
    let (all_pct, all_px) = (cols.iter().filter_map(pct).sum::<f32>(), cols.iter().filter_map(px).sum::<f32>());
    let auto = cols.iter().filter(|c| pct(c).is_none() && px(c).is_none()).count();
    let left = (room - all_pct).max(0.0);
    let k = if all_px > room || fill && auto == 0 && all_px > 0.0 && all_px < left { left / all_px } else { 1.0 };
    let left = (room - all_px * k).max(0.0);
    let kp = if all_pct > left || fill && auto == 0 && all_pct > 0.0 && all_pct < left { left / all_pct } else { 1.0 };
    let each = (left - all_pct * kp).max(0.0) / auto.max(1) as f32;
    cols.iter().map(|c| pct(c).map(|w| w * kp).or(px(c).map(|w| w * k)).unwrap_or(each)).collect()
}

/// Columns made narrower to share `room`: all in proportion, but none narrower than its `least`.
pub fn squeeze(cols: &[f32], least: &[f32], room: f32) -> Vec<f32> {
    let mut out = vec![None; cols.len()];
    loop {
        let free: Vec<usize> = (0..cols.len()).filter(|i| out[*i].is_none()).collect();
        let all: f32 = free.iter().map(|i| cols[*i]).sum();
        let left = (room - out.iter().flatten().sum::<f32>()).max(0.0);
        let k = if all > 0.0 { (left / all).min(1.0) } else { 1.0 };
        // (what's wider than its column sticks out of it anyway)
        let stuck: Vec<usize> = free.iter().copied().filter(|i| cols[*i] * k < least[*i].min(cols[*i])).collect();
        if stuck.is_empty() {
            free.iter().for_each(|i| out[*i] = Some(cols[*i] * k));
            return out.into_iter().flatten().collect();
        }
        stuck.iter().for_each(|i| out[*i] = Some(least[*i].min(cols[*i])));
    }
}

/// How narrow and how wide the columns of a table are together. `whole`: a column that's to be a
/// third of it makes the table three times as wide as that column (not in another table's cell).
pub fn limits(cols: &[Col], whole: bool) -> (f32, f32) {
    let cols = || cols.iter().filter(|c| c.real);
    let (min, mut max) = (cols().map(|c| c.min).sum::<f32>(), cols().map(|c| c.max).sum::<f32>());
    let pct = cols().filter_map(|c| c.pct).sum::<f32>().min(100.0);
    if whole && pct > 0.0 {
        let rest: f32 = cols().filter(|c| c.pct.is_none_or(|p| p <= 0.0)).map(|c| c.max).sum();
        if rest > 0.0 {
            max = max.max(if pct >= 100.0 { WIDE } else { rest * 100.0 / (100.0 - pct) });
        }
        for c in cols() {
            if let Some(p) = c.pct.filter(|p| *p > 0.0) {
                max = max.max(c.max * 100.0 / p);
            }
        }
    }
    (min, max.max(min))
}

/// Wider than any room there is.
pub const WIDE: f32 = 1_000_000.0;

/// What a row asks for.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct High {
    pub h: f32,
    pub pct: Option<f32>,
    /// it or one of its cells says how high it is
    pub fixed: bool,
    /// a cell over several rows begins in it
    pub begins: bool,
}

/// Makes rows higher that are to be `want` high together. `over`: for a cell over all of them
/// (else for the table). `gap`: the room between two.
pub fn taller(rows: &mut [High], want: f32, gap: f32, over: bool) {
    if rows.is_empty() {
        return;
    }
    let mut extra = want - gap * (rows.len() - 1) as f32 - rows.iter().map(|r| r.h).sum::<f32>();
    if extra <= 0.0 {
        return;
    }
    let old: Vec<High> = rows.to_vec();
    let mut grow = |who: &[usize], extra: f32, by: &dyn Fn(usize) -> f32| {
        let mut out = vec![0.0; rows.len()];
        hand_out(&mut out, who, extra, by);
        rows.iter_mut().zip(out).for_each(|(r, o)| r.h += o);
    };
    // (percentages of the table's height; what a cell over several rows would be isn't known)
    let lack = |i: usize| old[i].pct.filter(|p| *p > 0.0 && !over).map_or(0.0, |p| (want * p / 100.0 - old[i].h).max(0.0));
    let who = |f: &dyn Fn(usize) -> bool| -> Vec<usize> { (0..old.len()).filter(|i| f(*i)).collect() };
    let lacking = who(&|i| lack(i) > 0.0);
    if !lacking.is_empty() {
        let all: f32 = lacking.iter().map(|i| lack(*i)).sum();
        grow(&lacking, all.min(extra), &lack);
        extra -= all.min(extra);
        if extra <= 0.0 {
            return;
        }
    }
    let begins = who(&|i| over && i > 0 && old[i].begins);
    if !begins.is_empty() {
        return grow(&begins, extra, &|_| 0.0);
    }
    let fixed = |i: usize| old[i].fixed && (old[i].pct.is_none() || !over);
    let empty = |i: usize| old[i].h <= 0.0 && lack(i) <= 0.0;
    // (as high as they are by now)
    let now: Vec<f32> = (0..old.len()).map(|i| old[i].h + lack(i)).collect();
    let loose = who(&|i| !empty(i) && !fixed(i));
    if !loose.is_empty() {
        return grow(&loose, extra, &|i| now[i]);
    }
    let none = who(&empty);
    if !none.is_empty() {
        if over && none.len() == old.len() {
            return grow(&none[none.len() - 1..], extra, &|_| 0.0);
        }
        if !over {
            let free = who(&|i| empty(i) && !fixed(i));
            return grow(if free.is_empty() { &none } else { &free }, extra, &|_| 0.0);
        }
    }
    grow(&who(&|i| !empty(i)), extra, &|i| now[i]);
}

#[cfg(test)]
mod tests {
    use super::*;

    fn col(min: f32, max: f32) -> Col {
        Col { min, max, real: true, ..Default::default() }
    }

    fn near(a: &[f32], b: &[f32]) {
        assert!(a.len() == b.len() && a.iter().zip(b).all(|(a, b)| (a - b).abs() < 0.05), "{a:?} instead of {b:?}");
    }

    #[test]
    fn columns() {
        let px = |w: f32| Col { fixed: true, ..col(10.0, w) };
        let pct = |p: f32| Col { pct: Some(p), ..col(10.0, 40.0) };
        // no room at all, some between the narrowest and the widest, more than they'd like
        near(&spread(&[col(50.0, 100.0), col(50.0, 300.0)], 80.0, true), &[50.0, 50.0]);
        near(&spread(&[col(50.0, 100.0), col(50.0, 300.0)], 250.0, true), &[75.0, 175.0]);
        near(&spread(&[col(50.0, 100.0), col(50.0, 300.0)], 800.0, true), &[200.0, 600.0]);
        // what's left goes to those that say nothing
        near(&spread(&[px(100.0), col(20.0, 50.0), pct(25.0)], 400.0, true), &[100.0, 200.0, 100.0]);
        near(&spread(&[px(100.0), px(300.0)], 800.0, true), &[200.0, 600.0]);
        near(&spread(&[pct(20.0), pct(30.0)], 100.0, true), &[40.0, 60.0]);
        // a column nobody begins in
        near(&spread(&[col(10.0, 10.0), Col::default(), col(10.0, 30.0)], 80.0, true), &[20.0, 0.0, 60.0]);

        // a wide cell makes the columns under it wider together, and its percentage is theirs
        let mut c = [col(10.0, 100.0), col(10.0, 300.0)];
        span(&mut c, &Col { pct: Some(40.0), ..col(20.0, 810.0) }, 10.0);
        near(&[c[0].max, c[1].max, c[0].pct.unwrap(), c[1].pct.unwrap()], &[200.0, 600.0, 10.0, 30.0]);
        assert_eq!(limits(&[pct(25.0), px(60.0)], true), (20.0, 160.0));
        assert_eq!(limits(&[pct(25.0), px(60.0)], false), (20.0, 100.0));
        assert_eq!(limits(&[pct(100.0), px(60.0)], true), (20.0, WIDE));

        // fixed: what's in them doesn't count
        near(&spread_fixed(&[px(100.0), pct(20.0), col(900.0, 900.0), col(0.0, 0.0)], 500.0, true), &[100.0, 100.0, 150.0, 150.0]);
        near(&spread_fixed(&[px(100.0), px(300.0)], 800.0, true), &[200.0, 600.0]);
        near(&spread_fixed(&[px(100.0), px(300.0)], 800.0, false), &[100.0, 300.0]);
    }

    /// In a window that's too narrow for the mail.
    #[test]
    fn narrower() {
        near(&squeeze(&[300.0, 100.0], &[0.0, 0.0], 200.0), &[150.0, 50.0]);
        // words aren't broken: the others give more
        near(&squeeze(&[300.0, 100.0, 100.0], &[20.0, 80.0, 0.0], 280.0), &[150.0, 80.0, 50.0]);
        // it isn't enough: as narrow as they get
        near(&squeeze(&[300.0, 100.0], &[120.0, 80.0], 150.0), &[120.0, 80.0]);
        // a word that sticks out of its column does so still, and nothing gets wider
        near(&squeeze(&[40.0, 200.0], &[90.0, 0.0], 140.0), &[40.0, 100.0]);
        near(&squeeze(&[40.0, 20.0], &[0.0, 0.0], 100.0), &[40.0, 20.0]);
        near(&squeeze(&[], &[], 100.0), &[]);
    }

    #[test]
    fn rows() {
        let r = |h: f32| High { h, ..Default::default() };
        let px = |h: f32| High { fixed: true, ..r(h) };
        let pct = |h: f32, p: f32| High { pct: Some(p), fixed: true, ..r(h) };
        let to = |rows: &[High], want: f32, over: bool| {
            let mut rows = rows.to_vec();
            taller(&mut rows, want, 0.0, over);
            rows.iter().map(|r| r.h).collect::<Vec<_>>()
        };
        near(&to(&[r(20.0), r(60.0)], 160.0, false), &[40.0, 120.0]);
        near(&to(&[px(20.0), r(60.0)], 160.0, false), &[20.0, 140.0]);
        near(&to(&[r(20.0), r(60.0)], 50.0, false), &[20.0, 60.0]);
        // first the percentages, then all in proportion to what they are by then
        near(&to(&[px(70.0), pct(20.0, 50.0)], 400.0, false), &[103.7, 296.3]);
        near(&to(&[px(70.0), r(20.0), pct(20.0, 50.0)], 400.0, false), &[70.0, 130.0, 200.0]);
        // a cell over several rows: the last one, if they're all empty
        near(&to(&[r(0.0), r(0.0)], 40.0, true), &[0.0, 40.0]);
    }
}
