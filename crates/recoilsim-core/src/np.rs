//! numpy's reductions as numpy computes them, so averages round the same way: `np.sum` is a
//! pairwise sum (8 lanes, blocks of 128) over chunks of 8192 elements.

fn pairwise(a: &[f64]) -> f64 {
    let n = a.len();
    if n < 8 {
        let mut r = 0.0;
        for x in a {
            r += x;
        }
        r
    } else if n <= 128 {
        let mut r = [a[0], a[1], a[2], a[3], a[4], a[5], a[6], a[7]];
        let mut i = 8;
        while i < n - (n % 8) {
            for j in 0..8 {
                r[j] += a[i + j];
            }
            i += 8;
        }
        let mut res = ((r[0] + r[1]) + (r[2] + r[3])) + ((r[4] + r[5]) + (r[6] + r[7]));
        while i < n {
            res += a[i];
            i += 1;
        }
        res
    } else {
        let mut n2 = n / 2;
        n2 -= n2 % 8;
        pairwise(&a[..n2]) + pairwise(&a[n2..])
    }
}

/// `np.sum` of a contiguous array.
pub fn sum(a: &[f64]) -> f64 {
    let mut r = 0.0;
    for c in a.chunks(8192) {
        r += pairwise(c);
    }
    r
}

/// `np.mean` (nan for an empty array).
pub fn mean(a: &[f64]) -> f64 {
    sum(a) / a.len() as f64
}

/// `np.std` (population).
pub fn std(a: &[f64]) -> f64 {
    let m = mean(a);
    let d: Vec<f64> = a.iter().map(|x| { let y = (x - m).abs(); y * y }).collect();
    (sum(&d) / a.len() as f64).sqrt()
}

/// `np.nanmean`
pub fn nanmean(a: &[f64]) -> f64 {
    let v: Vec<f64> = a.iter().map(|x| if x.is_nan() { 0.0 } else { *x }).collect();
    let cnt = a.iter().filter(|x| !x.is_nan()).count();
    sum(&v) / cnt as f64
}

/// `np.nanmedian`
pub fn nanmedian(a: &[f64]) -> f64 {
    let mut v: Vec<f64> = a.iter().cloned().filter(|x| !x.is_nan()).collect();
    if v.is_empty() {
        return f64::NAN;
    }
    v.sort_by(|x, y| x.partial_cmp(y).unwrap());
    let n = v.len();
    if n % 2 == 1 { v[n / 2] } else { (v[n / 2 - 1] + v[n / 2]) / 2.0 }
}

/// `np.interp(x, xp, fp)` (xp increasing).
pub fn interp(x: f64, xp: &[f64], fp: &[f64]) -> f64 {
    let n = xp.len();
    if n == 0 {
        return f64::NAN;
    }
    if x.is_nan() {
        return x;
    }
    if n == 1 {
        return fp[0];
    }
    if x < xp[0] {
        return fp[0];
    }
    if x > xp[n - 1] {
        return fp[n - 1];
    }
    if x == xp[n - 1] {
        return fp[n - 1];
    }
    // last j with xp[j] <= x
    let j = xp.partition_point(|v| *v <= x) - 1;
    if xp[j] == x {
        return fp[j];
    }
    let slope = (fp[j + 1] - fp[j]) / (xp[j + 1] - xp[j]);
    let mut r = slope * (x - xp[j]) + fp[j];
    if r.is_nan() {
        r = slope * (x - xp[j + 1]) + fp[j + 1];
        if r.is_nan() && fp[j] == fp[j + 1] {
            r = fp[j];
        }
    }
    r
}

/// `np.arange(start, stop, step)` for floats, as numpy fills it.
pub fn arange(start: f64, stop: f64, step: f64) -> Vec<f64> {
    let len = ((stop - start) / step).ceil();
    if len.is_nan() || len <= 0.0 {
        return vec![];
    }
    let len = len as usize;
    let mut out = Vec::with_capacity(len);
    out.push(start);
    if len > 1 {
        let next = start + step;
        out.push(next);
        let delta = next - start;
        for i in 2..len {
            out.push(start + i as f64 * delta);
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn interp_like_numpy() {
        let xp = [0.0, 10.0, 10.0, 20.0];
        let fp = [5.0, 5.0, 3.0, 1.0];
        assert_eq!(interp(-1.0, &xp, &fp), 5.0);
        assert_eq!(interp(10.0, &xp, &fp), 3.0);
        assert_eq!(interp(15.0, &xp, &fp), 2.0);
        assert_eq!(interp(25.0, &xp, &fp), 1.0);
    }

    #[test]
    fn arange_values() {
        assert_eq!(arange(0.5, 7.0, 2.0), vec![0.5, 2.5, 4.5, 6.5]);
        assert_eq!(arange(0.0, 0.75, 0.25), vec![0.0, 0.25, 0.5]);
    }
}

/// numpy's `Tag::less` for doubles: NaN sorts last.
#[inline]
fn nan_less(a: f64, b: f64) -> bool {
    a < b || (b.is_nan() && !a.is_nan())
}

/// `np.argsort(v)` (kind "quicksort") as numpy's generic code does it (npysort/quicksort.cpp,
/// `aquicksort_`): an introsort, median-of-3 partitions, insertion sort up to 16 elements,
/// heapsort past the depth limit. Equal values come out in the order this gives (not stable past
/// 16 elements). This is what numpy does without its AVX2 / AVX-512 sorts: the site's old
/// Python engine (Pyodide) did exactly this.
pub fn argsort(v: &[f64]) -> Vec<usize> {
    const SMALL_QUICKSORT: usize = 15;
    let num = v.len();
    let mut t: Vec<usize> = (0..num).collect();
    if num < 2 {
        return t;
    }
    let mut stack: Vec<(usize, usize, i32)> = vec![];
    let (mut pl, mut pr) = (0usize, num - 1);
    let mut cdepth = 2 * (usize::BITS - 1 - num.leading_zeros()) as i32;
    loop {
        if cdepth < 0 {
            aheapsort(v, &mut t[pl..=pr]);
        } else {
            while pr - pl > SMALL_QUICKSORT {
                let pm = pl + ((pr - pl) >> 1);
                if nan_less(v[t[pm]], v[t[pl]]) {
                    t.swap(pm, pl);
                }
                if nan_less(v[t[pr]], v[t[pm]]) {
                    t.swap(pr, pm);
                }
                if nan_less(v[t[pm]], v[t[pl]]) {
                    t.swap(pm, pl);
                }
                let vp = v[t[pm]];
                let mut pi = pl;
                let mut pj = pr - 1;
                t.swap(pm, pj);
                loop {
                    loop {
                        pi += 1;
                        if !nan_less(v[t[pi]], vp) {
                            break;
                        }
                    }
                    loop {
                        pj -= 1;
                        if !nan_less(vp, v[t[pj]]) {
                            break;
                        }
                    }
                    if pi >= pj {
                        break;
                    }
                    t.swap(pi, pj);
                }
                let pk = pr - 1;
                t.swap(pi, pk);
                // the larger part waits on the stack
                cdepth -= 1;
                if pi - pl < pr - pi {
                    stack.push((pi + 1, pr, cdepth));
                    pr = pi - 1;
                } else {
                    stack.push((pl, pi - 1, cdepth));
                    pl = pi + 1;
                }
            }
            // insertion sort
            for pi in pl + 1..=pr {
                let vi = t[pi];
                let vp = v[vi];
                let mut pj = pi;
                while pj > pl && nan_less(vp, v[t[pj - 1]]) {
                    t[pj] = t[pj - 1];
                    pj -= 1;
                }
                t[pj] = vi;
            }
        }
        match stack.pop() {
            Some((l, r, d)) => {
                pl = l;
                pr = r;
                cdepth = d;
            }
            None => break,
        }
    }
    t
}

/// numpy's `aheapsort_` on a slice of indices.
fn aheapsort(v: &[f64], tosort: &mut [usize]) {
    let n0 = tosort.len();
    // 1-based heap indexing, as numpy's
    let a = |t: &[usize], i: usize| t[i - 1];
    let mut n = n0;
    let mut l = n >> 1;
    while l > 0 {
        let tmp = a(tosort, l);
        let (mut i, mut j) = (l, l << 1);
        while j <= n {
            if j < n && nan_less(v[a(tosort, j)], v[a(tosort, j + 1)]) {
                j += 1;
            }
            if nan_less(v[tmp], v[a(tosort, j)]) {
                tosort[i - 1] = a(tosort, j);
                i = j;
                j += j;
            } else {
                break;
            }
        }
        tosort[i - 1] = tmp;
        l -= 1;
    }
    while n > 1 {
        let tmp = a(tosort, n);
        tosort[n - 1] = a(tosort, 1);
        n -= 1;
        let (mut i, mut j) = (1usize, 2usize);
        while j <= n {
            if j < n && nan_less(v[a(tosort, j)], v[a(tosort, j + 1)]) {
                j += 1;
            }
            if nan_less(v[tmp], v[a(tosort, j)]) {
                tosort[i - 1] = a(tosort, j);
                i = j;
                j += j;
            } else {
                break;
            }
        }
        tosort[i - 1] = tmp;
    }
}
