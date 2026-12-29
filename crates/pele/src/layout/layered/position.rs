use super::{Adjacent, Graph, LayeredOptions};

/// Brandes-Köpf horizontal coordinate assignment: four aligned layouts, balanced.
pub fn position(g: &mut Graph, opt: &LayeredOptions) -> Vec<f64> {
    let n = g.w.len();
    let gap: Vec<f64> = (0..n).map(|v| g.half_room(opt, v)).collect();

    // Neighbours in left-to-right order, so the medians can be read off directly.
    for v in 0..n {
        g.succ.of_mut(v).sort_unstable_by_key(|&e| (g.pos[g.to[e]], e));
        g.pred.of_mut(v).sort_unstable_by_key(|&e| (g.pos[g.from[e]], e));
    }
    let g = &*g;
    let conflict = conflicts(g);
    let mut results = [(true, false), (true, true), (false, false), (false, true)].map(|(up, right)| aligned(g, &gap, &conflict, up, right));

    let bounds = results.each_ref().map(|xs| {
        let sides = xs.iter().zip(&g.w);
        sides.fold((f64::INFINITY, f64::NEG_INFINITY), |(lo, hi), (x, w)| (lo.min(x - w / 2.0), hi.max(x + w / 2.0)))
    });
    let mut narrowest = 0;
    for k in 1..4 {
        if bounds[k].1 - bounds[k].0 < bounds[narrowest].1 - bounds[narrowest].0 {
            narrowest = k;
        }
    }
    for (k, xs) in results.iter_mut().enumerate() {
        let delta = if k % 2 == 0 { bounds[narrowest].0 - bounds[k].0 } else { bounds[narrowest].1 - bounds[k].1 };
        for x in xs {
            *x += delta;
        }
    }
    let middle = |i: usize| {
        let mut four = results.each_ref().map(|xs| xs[i]);
        four.sort_by(f64::total_cmp);
        (four[1] + four[2]) / 2.0
    };
    (0..n).map(middle).collect()
}

// An edge between two real nodes may not cross a dummy-to-dummy segment; marks those that would.
fn conflicts(g: &Graph) -> Vec<bool> {
    let mut conflict = vec![false; g.from.len()];
    for r in 1..=g.max_rank {
        let layer = g.layer(r);
        let mut k0 = 0;
        let mut scan = layer.start;
        for i in layer.clone() {
            let v = g.order[i];
            let above = g.pred.of(v).first().map(|&e| g.from[e]);
            let inner = above.filter(|&u| g.kind[v].is_dummy() && g.kind[u].is_dummy());
            if inner.is_none() && i + 1 < layer.end {
                continue;
            }
            let k1 = inner.map_or(g.layer(r - 1).len(), |u| g.pos[u]);
            for &w in &g.order[scan..=i] {
                for &e in g.pred.of(w) {
                    let u = g.from[e];
                    let up = g.pos[u];
                    if (up < k0 || k1 < up) && !(g.kind[w].is_dummy() && g.kind[u].is_dummy()) {
                        conflict[e] = true;
                    }
                }
            }
            scan = i + 1;
            k0 = k1;
        }
    }
    conflict
}

// One layout: each node in line with a median neighbour in the rank above or below, packed from
// the left or right.
fn aligned(g: &Graph, gap: &[f64], conflict: &[bool], up: bool, right: bool) -> Vec<f64> {
    let n = g.w.len();
    let mut root: Vec<usize> = (0..n).collect();
    let mut align = root.clone();
    // Offset of each node from its block's root, so that aligned edges meet at their attachment points.
    let mut shift = vec![0.0; n];
    let (list, other, own_dx, other_dx) =
        if up { (&g.pred, &g.from, &g.to_dx, &g.from_dx) } else { (&g.succ, &g.to, &g.from_dx, &g.to_dx) };

    for step in 0..=g.max_rank {
        let r = if up { step } else { g.max_rank - step };
        let layer = g.layer(r);
        // The place of the last neighbour that was aligned with, in the direction of packing.
        let mut last: Option<usize> = None;
        for k in 0..layer.len() {
            let v = g.order[if right { layer.end - 1 - k } else { layer.start + k }];
            let edges = list.of(v);
            if edges.is_empty() {
                continue;
            }
            let (lo, hi) = (edges[(edges.len() - 1) / 2], edges[edges.len() / 2]);
            for e in if right { [hi, lo] } else { [lo, hi] } {
                let w = other[e];
                let passes = last.is_none_or(|last| if right { g.pos[w] < last } else { g.pos[w] > last });
                if align[v] == v && passes && !conflict[e] {
                    align[w] = v;
                    root[v] = root[w];
                    align[v] = root[w];
                    shift[v] = shift[w] + other_dx[e] - own_dx[e];
                    last = Some(g.pos[w]);
                }
            }
        }
    }

    // The room that blocks beside each other need between their roots.
    let mut apart: Vec<(usize, usize, f64)> = Vec::with_capacity(n);
    for r in 0..=g.max_rank {
        for pair in g.order[g.layer(r)].windows(2) {
            let (a, b) = if right { (pair[1], pair[0]) } else { (pair[0], pair[1]) };
            let sep = gap[a] + gap[b];
            let room = if right { sep - shift[a] + shift[b] } else { sep + shift[a] - shift[b] };
            apart.push((root[a], root[b], room));
        }
    }
    let after = Adjacent::new(n, apart.len(), |i| Some(apart[i].0));
    let mut waiting = vec![0; n];
    for &(_, b, _) in &apart {
        waiting[b] += 1;
    }
    let mut x = vec![0.0; n];
    let mut topo: Vec<usize> = (0..n).filter(|&v| root[v] == v && waiting[v] == 0).collect();
    let mut q = 0;
    while let Some(&v) = topo.get(q) {
        q += 1;
        for &i in after.of(v) {
            let (_, w, room) = apart[i];
            if x[v] + room > x[w] {
                x[w] = x[v] + room;
            }
            waiting[w] -= 1;
            if waiting[w] == 0 {
                topo.push(w);
            }
        }
    }
    for &v in topo.iter().rev() {
        let most = after.of(v).iter().map(|&i| x[apart[i].1] - apart[i].2).fold(f64::INFINITY, f64::min);
        if most != f64::INFINITY && most > x[v] {
            x[v] = most;
        }
    }
    (0..n).map(|v| if right { -x[root[v]] } else { x[root[v]] } + shift[v]).collect()
}
