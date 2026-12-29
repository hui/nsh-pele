use super::Subset;
use crate::js;
use crate::svg::builder::num;
use crate::util::hash::{HashMap, HashSet};
use std::cmp::Ordering;
use std::f64::consts::PI;

#[derive(Debug, Clone)]
pub struct Circle {
    pub id: String,
    pub x: f64,
    pub y: f64,
    pub r: f64,
}

// Where the content of a region goes: the point inside all of `inside` and outside every other
// circle that is farthest from their outlines, and how far that is. A margin of 0 or less means
// the circles as placed leave the region empty.
#[derive(Debug, Clone, Copy)]
pub struct Spot {
    pub x: f64,
    pub y: f64,
    pub margin: f64,
}

const TAU: f64 = PI * 2.0;

// For every overlap of three or more sets, adds the pairwise overlaps it implies and the diagram
// does not state, a quarter of the smaller set each, so that the circles are drawn overlapping.
fn pairwise_subsets(subsets: &[Subset]) -> Vec<(&str, &str, f64)> {
    let mut present: HashSet<Vec<&str>> = HashSet::default();
    let mut sizes: HashMap<&str, f64> = HashMap::default();
    for subset in subsets {
        let mut sets: Vec<&str> = subset.sets.iter().map(String::as_str).collect();
        sets.sort_by(|a, b| super::compare16(a, b));
        present.insert(sets);
        if let [only] = subset.sets.as_slice() {
            sizes.insert(only, subset.size);
        }
    }
    let mut pairs: Vec<(&str, &str, f64)> = Vec::new();
    for subset in subsets {
        if subset.sets.len() == 2 {
            pairs.push((&subset.sets[0], &subset.sets[1], subset.size));
        }
    }
    for subset in subsets {
        if subset.sets.len() < 3 {
            continue;
        }
        let mut members: Vec<&str> = subset.sets.iter().map(String::as_str).collect();
        members.sort_by(|a, b| super::compare16(a, b));
        for i in 0..members.len() - 1 {
            for j in i + 1..members.len() {
                let pair = vec![members[i], members[j]];
                if !present.insert(pair) {
                    continue;
                }
                let size = match (sizes.get(members[i]), sizes.get(members[j])) {
                    (Some(&a), Some(&b)) => js::min(a, b) / 4.0,
                    _ => 2.5,
                };
                pairs.push((members[i], members[j], size));
            }
        }
    }
    pairs
}

// The area two circles share when their centers are d apart.
pub fn lens_area(r1: f64, r2: f64, d: f64) -> f64 {
    if d >= r1 + r2 {
        return 0.0;
    }
    let small = js::min(r1, r2);
    if d <= (r1 - r2).abs() {
        return PI * small * small;
    }
    let a1 = r1 * r1 * ((d * d + r1 * r1 - r2 * r2) / (2.0 * d * r1)).acos();
    let a2 = r2 * r2 * ((d * d + r2 * r2 - r1 * r1) / (2.0 * d * r2)).acos();
    let a3 = 0.5 * js::max((-d + r1 + r2) * (d + r1 - r2) * (d - r1 + r2) * (d + r1 + r2), 0.0).sqrt();
    a1 + a2 - a3
}

// How far apart two circles sit for their overlap to have the given area. The area falls as the
// distance grows, so bisection finds it.
pub fn distance_for_overlap(r1: f64, r2: f64, area: f64) -> f64 {
    let mut low = (r1 - r2).abs();
    let mut high = r1 + r2;
    if area.partial_cmp(&0.0) != Some(Ordering::Greater) {
        return high;
    }
    if area >= PI * js::min(r1, r2).powi(2) {
        return low;
    }
    for _ in 0..48 {
        let middle = (low + high) / 2.0;
        if lens_area(r1, r2, middle) > area {
            low = middle;
        } else {
            high = middle;
        }
    }
    (low + high) / 2.0
}

// How far a point is from the nearest outline it must stay within or without. Gives up, with
// some value below `floor`, as soon as the point cannot reach `floor`.
fn margin(circles: &[Circle], inside: &[usize], outside: &[usize], x: f64, y: f64, floor: f64) -> f64 {
    let mut best = f64::INFINITY;
    for &i in inside {
        let c = &circles[i];
        let dx = x - c.x;
        let dy = y - c.y;
        let room = c.r - (dx * dx + dy * dy).sqrt();
        if room < best {
            if room < floor {
                return room;
            }
            best = room;
        }
    }
    for &i in outside {
        let c = &circles[i];
        let dx = x - c.x;
        let dy = y - c.y;
        let room = (dx * dx + dy * dy).sqrt() - c.r;
        if room < best {
            if room < floor {
                return room;
            }
            best = room;
        }
    }
    best
}

// Finds the roomiest point of a region by sampling the smallest of its circles on a grid and then
// walking uphill from the best sample. Ties go to the point nearest the middle of the region, so
// a symmetric arrangement gets symmetric labels.
pub fn find_spot(circles: &[Circle], inside: &[usize], outside: &[usize]) -> Spot {
    let mut cx = 0.0;
    let mut cy = 0.0;
    let mut smallest = &circles[inside[0]];
    let count = inside.len() as f64;
    for &i in inside {
        let c = &circles[i];
        cx += c.x / count;
        cy += c.y / count;
        if c.r < smallest.r {
            smallest = c;
        }
    }
    let r = smallest.r;
    let mut x = cx;
    let mut y = cy;
    let mut best = margin(circles, inside, outside, x, y, f64::NEG_INFINITY);
    let mut off = 0.0;
    let mut consider = |px: f64, py: f64, x: &mut f64, y: &mut f64| {
        let m = margin(circles, inside, outside, px, py, best - r * 1e-9);
        if m.partial_cmp(&(best - r * 1e-9)) != Some(Ordering::Greater) {
            return false;
        }
        let distance = js::hypot(px - cx, py - cy);
        if m > best + r * 1e-9 || distance < off - r * 1e-9 {
            best = m;
            off = distance;
            *x = px;
            *y = py;
            return true;
        }
        false
    };
    const GRID: i32 = 10;
    let grid = f64::from(GRID);
    for gy in -GRID..=GRID {
        for gx in -GRID..=GRID {
            if gx * gx + gy * gy <= GRID * GRID {
                consider(smallest.x + (f64::from(gx) * r) / grid, smallest.y + (f64::from(gy) * r) / grid, &mut x, &mut y);
            }
        }
    }
    let mut step = r / grid;
    let mut round = 0;
    while round < 40 && step > r * 1e-6 {
        let mut moved = false;
        for k in 0..8 {
            let angle = (f64::from(k) * TAU) / 8.0;
            let (px, py) = (x + angle.cos() * step, y + angle.sin() * step);
            if consider(px, py, &mut x, &mut y) {
                moved = true;
            }
        }
        if !moved {
            step /= 2.0;
        }
        round += 1;
    }
    Spot { x, y, margin: best }
}

// Places one circle per set, with areas in proportion to the sizes of the sets and each pair as
// far apart as its overlap asks: one, two and three sets exactly, more by relaxing a ring of
// circles toward those distances. Lengths are in units of the square root of a size.
pub fn layout_circles(subsets: &[Subset]) -> Vec<Circle> {
    let mut sizes: Vec<(&str, f64)> = Vec::new();
    let mut index: HashMap<&str, usize> = HashMap::default();
    for subset in subsets {
        for id in &subset.sets {
            if !index.contains_key(id.as_str()) {
                index.insert(id, sizes.len());
                sizes.push((id, 10.0));
            }
        }
    }
    for subset in subsets {
        if let [only] = subset.sets.as_slice() {
            sizes[index[only.as_str()]].1 = subset.size;
        }
    }

    let mut largest = sizes.iter().fold(0.0, |largest, &(_, size)| if size.is_finite() && size > largest { size } else { largest });
    if largest == 0.0 {
        largest = 10.0;
    }
    let widest = (largest / PI).sqrt();
    let mut circles: Vec<Circle> = sizes
        .iter()
        .map(|&(id, size)| {
            // A set too small to hold its name, or with no size at all, still gets a circle that shows.
            let r = if size.is_finite() && size > 0.0 { (size / PI).sqrt() } else { 0.0 };
            Circle { id: id.into(), x: 0.0, y: 0.0, r: js::max(r, widest * 0.3) }
        })
        .collect();
    let n = circles.len();
    if n < 2 {
        return circles;
    }

    // The overlap each pair was given, by the indexes of its circles.
    let mut overlaps: HashMap<usize, f64> = HashMap::default();
    for (a, b, size) in pairwise_subsets(subsets) {
        let (a, b) = (index[a], index[b]);
        if a != b {
            overlaps.insert(a.min(b) * n + a.max(b), size);
        }
    }
    // How far apart each overlapping pair should be. Pairs that do not overlap only have to keep a gap.
    let wanted: HashMap<usize, f64> =
        overlaps.iter().map(|(&key, &area)| (key, distance_for_overlap(circles[key / n].r, circles[key % n].r, area))).collect();
    let gap = widest * 0.15;
    let distance = |circles: &[Circle], a: usize, b: usize| wanted.get(&(a * n + b)).copied().unwrap_or(circles[a].r + circles[b].r + gap);

    if n == 2 {
        circles[1].x = distance(&circles, 0, 1);
        return circles;
    }

    if n == 3 {
        // Two sets side by side and the third below, the corners of a triangle whose sides are the
        // three distances. An overlap of all three has to exist, so the triangle shrinks until it does.
        let mut ab = distance(&circles, 0, 1);
        let mut ac = distance(&circles, 0, 2);
        let mut bc = distance(&circles, 1, 2);
        let triple = subsets.iter().any(|subset| subset.sets.iter().collect::<HashSet<_>>().len() == 3);
        for _ in 0..40 {
            let x = if ab > 0.0 { (ab * ab + ac * ac - bc * bc) / (2.0 * ab) } else { 0.0 };
            circles[1].x = ab;
            circles[2].x = js::max(-ac, js::min(ac, x));
            circles[2].y = js::max(ac * ac - x * x, 0.0).sqrt();
            if !triple || find_spot(&circles, &[0, 1, 2], &[]).margin > widest * 0.12 {
                break;
            }
            ab *= 0.94;
            ac *= 0.94;
            bc *= 0.94;
        }
        return circles;
    }

    let total = circles.iter().fold(0.0, |total, c| total + (2.0 * c.r + gap));
    let rounds = 300.min(3_000_000 / (n * n));
    if n <= 64 {
        let ring = total / TAU;
        for (i, c) in circles.iter_mut().enumerate() {
            let angle = (i as f64 * TAU) / n as f64 - PI / 2.0;
            c.x = angle.cos() * ring;
            c.y = angle.sin() * ring;
        }
    } else {
        let columns = (n as f64).sqrt().ceil() as usize;
        let cell = 2.0 * widest + gap;
        for (i, c) in circles.iter_mut().enumerate() {
            c.x = (i % columns) as f64 * cell;
            c.y = (i / columns) as f64 * cell;
        }
    }
    let mut dx = vec![0.0; n];
    let mut dy = vec![0.0; n];
    let mut pulls = vec![0u32; n];
    for _ in 0..rounds {
        dx.fill(0.0);
        dy.fill(0.0);
        pulls.fill(0);
        for a in 0..n {
            for b in a + 1..n {
                let overlap = wanted.get(&(a * n + b)).copied();
                let apart = circles[a].r + circles[b].r + gap;
                let mut ux = circles[b].x - circles[a].x;
                let mut uy = circles[b].y - circles[a].y;
                let mut length = js::hypot(ux, uy);
                if overlap.is_none() && length >= apart {
                    continue;
                }
                if length < 1e-9 {
                    ux = ((a + b) as f64).cos();
                    uy = ((a + b) as f64).sin();
                    length = 1.0;
                }
                let step = (length - overlap.unwrap_or(apart)) / 2.0 / length;
                dx[a] += ux * step;
                dy[a] += uy * step;
                dx[b] -= ux * step;
                dy[b] -= uy * step;
                pulls[a] += 1;
                pulls[b] += 1;
            }
        }
        for (i, c) in circles.iter_mut().enumerate() {
            if pulls[i] == 0 {
                continue;
            }
            c.x += dx[i] / f64::from(pulls[i]);
            c.y += dy[i] / f64::from(pulls[i]);
        }
    }
    circles
}

struct Corner {
    x: f64,
    y: f64,
    a: usize,
    b: usize,
}

// The outline of the region all the given circles share, as an SVG path, or '' if they share none.
pub fn region_path(circles: &[Circle]) -> String {
    let whole = |c: &Circle| {
        let (r, y) = (num(c.r), num(c.y));
        let (left, right) = (num(c.x - c.r), num(c.x + c.r));
        text!("M{left},{y}A{r},{r} 0 1 1 {right},{y}A{r},{r} 0 1 1 {left},{y}Z")
    };
    if let [only] = circles {
        return whole(only);
    }
    let within = |x: f64, y: f64, skip: usize, other: usize| {
        circles.iter().enumerate().all(|(k, c)| k == skip || k == other || js::hypot(x - c.x, y - c.y).partial_cmp(&(c.r * (1.0 + 1e-9))) != Some(Ordering::Greater))
    };
    // The corners of the region: where two outlines cross inside all the other circles.
    let mut corners: Vec<Corner> = Vec::new();
    for i in 0..circles.len() {
        for j in i + 1..circles.len() {
            let (a, b) = (&circles[i], &circles[j]);
            let d = js::hypot(b.x - a.x, b.y - a.y);
            if d >= a.r + b.r || d <= (a.r - b.r).abs() || d == 0.0 {
                continue;
            }
            let along = (a.r * a.r - b.r * b.r + d * d) / (2.0 * d);
            let up = js::max(a.r * a.r - along * along, 0.0).sqrt();
            let mx = a.x + ((b.x - a.x) * along) / d;
            let my = a.y + ((b.y - a.y) * along) / d;
            for sign in [1.0, -1.0] {
                let x = mx + (sign * up * (b.y - a.y)) / d;
                let y = my - (sign * up * (b.x - a.x)) / d;
                if within(x, y, i, j) {
                    corners.push(Corner { x, y, a: i, b: j });
                }
            }
        }
    }
    if corners.len() < 2 {
        // No corners: either one circle lies inside all the others, or there is nothing shared.
        let mut smallest = 0;
        for (k, c) in circles.iter().enumerate() {
            if c.r < circles[smallest].r {
                smallest = k;
            }
        }
        let s = &circles[smallest];
        for (k, c) in circles.iter().enumerate() {
            if k != smallest && js::hypot(c.x - s.x, c.y - s.y) + s.r > c.r * (1.0 + 1e-9) {
                return String::new();
            }
        }
        return whole(s);
    }
    let mut cx = 0.0;
    let mut cy = 0.0;
    let count = corners.len() as f64;
    for p in &corners {
        cx += p.x / count;
        cy += p.y / count;
    }
    corners.sort_by(|p, q| {
        let difference = (p.y - cy).atan2(p.x - cx) - (q.y - cy).atan2(q.x - cx);
        difference.partial_cmp(&0.0).unwrap_or(Ordering::Equal)
    });
    let mut d = String::new();
    for (i, from) in corners.iter().enumerate() {
        let to = &corners[(i + 1) % corners.len()];
        if i == 0 {
            d = text!("M{},{}", num(from.x), num(from.y));
        }
        // The side between two corners is an arc of a circle that passes through both; of those, the
        // one whose arc stays inside the others.
        let mut arc = None;
        let mut large = 0;
        let mut narrowest = f64::INFINITY;
        for k in [from.a, from.b] {
            if k != to.a && k != to.b {
                continue;
            }
            let c = &circles[k];
            let start = (from.y - c.y).atan2(from.x - c.x);
            let mut sweep = (to.y - c.y).atan2(to.x - c.x) - start;
            if sweep <= 0.0 {
                sweep += TAU;
            }
            let mx = c.x + c.r * (start + sweep / 2.0).cos();
            let my = c.y + c.r * (start + sweep / 2.0).sin();
            let width = js::hypot(mx - (from.x + to.x) / 2.0, my - (from.y + to.y) / 2.0);
            if width < narrowest {
                narrowest = width;
                arc = Some(c);
                large = u8::from(sweep > PI);
            }
        }
        match arc {
            None => d += &text!("L{},{}", num(to.x), num(to.y)),
            Some(arc) => d += &text!("A{},{} 0 {large} 1 {},{}", num(arc.r), num(arc.r), num(to.x), num(to.y)),
        }
    }
    d + "Z"
}
