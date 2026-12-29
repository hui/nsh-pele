use super::{Adjacent, Graph, LNode, compare};
use std::cmp::Ordering;

const MAX_SWEEPS: usize = 24;

/// Orders the nodes in each rank so that few edges cross. Returns the crossings that are left, and
/// those there were before grouping or reordering. Positions have to be set again afterwards.
pub fn reduce_crossings(g: &mut Graph, nodes: &[LNode]) -> (usize, usize) {
    let widest = (0..=g.max_rank).map(|r| g.layer(r).len()).max().unwrap_or(0);
    if widest < 2 {
        return (0, 0);
    }
    let places = g.offsets.then(|| Places::new(g));
    let depth = |group: usize| std::iter::successors(Some(group), |&gr| g.group_parent[gr]).count();
    let depth = (0..g.group_parent.len()).map(depth).collect();
    let groups = vec![Members::default(); g.group_parent.len()];
    let mut o = Reducer { g, nodes, places, depth, groups, targets: Vec::new(), tree: Vec::new() };
    o.reduce()
}

/// With offsets, edges that reach one node at different offsets take separate places along it.
struct Places {
    /// The place of each segment among those of the node it reaches.
    of: Vec<usize>,
    /// How many places each node has.
    count: Vec<usize>,
    /// The segments that leave each node, by their offsets.
    leaving: Adjacent,
}

impl Places {
    // Neither depends on the order of the nodes.
    fn new(g: &Graph) -> Self {
        let n = g.w.len();
        let mut places = Places { of: vec![0; g.from.len()], count: vec![1; n], leaving: g.succ.clone() };
        for v in 0..n {
            places.leaving.of_mut(v).sort_by(|&a, &b| compare(g.from_dx[a], g.from_dx[b]));
            let mut arriving = g.pred.of(v).to_vec();
            arriving.sort_by(|&a, &b| compare(g.to_dx[a], g.to_dx[b]));
            for pair in arriving.windows(2) {
                if g.to_dx[pair[1]] != g.to_dx[pair[0]] {
                    places.count[v] += 1;
                }
                places.of[pair[1]] = places.count[v] - 1;
            }
        }
        places
    }
}

// The members that a group has in the rank being arranged.
#[derive(Clone, Default)]
struct Members {
    sum: f64,
    count: usize,
    first: usize,
}

struct Reducer<'a> {
    g: &'a mut Graph,
    nodes: &'a [LNode],
    places: Option<Places>,
    // How many groups deep each group is, itself included.
    depth: Vec<usize>,
    groups: Vec<Members>,
    // Buffers of `count`.
    targets: Vec<usize>,
    tree: Vec<usize>,
}

impl Reducer<'_> {
    fn count(&mut self) -> usize {
        let g = &*self.g;
        let mut total = 0;
        let mut starts = vec![0; if self.places.is_some() { g.w.len() } else { 0 }];
        for r in 0..g.max_rank {
            let mut south = g.layer(r + 1).len();
            if let Some(places) = &self.places {
                south = 0;
                for &v in &g.order[g.layer(r + 1)] {
                    starts[v] = south;
                    south += places.count[v];
                }
            }
            if south < 2 {
                continue;
            }
            let targets = &mut self.targets;
            targets.clear();
            for &v in &g.order[g.layer(r)] {
                let from = targets.len();
                match &self.places {
                    None => {
                        targets.extend(g.succ.of(v).iter().map(|&e| g.pos[g.to[e]]));
                        targets[from..].sort_unstable();
                    }
                    Some(places) => {
                        let leaving = places.leaving.of(v);
                        targets.extend(leaving.iter().map(|&e| starts[g.to[e]] + places.of[e]));
                        // Sort equal-offset edges by destination to avoid counting shared endpoints as crossings.
                        let mut at = from;
                        for run in leaving.chunk_by(|&a, &b| g.from_dx[a] == g.from_dx[b]) {
                            targets[at..at + run.len()].sort_unstable();
                            at += run.len();
                        }
                    }
                }
            }
            if targets.len() < 2 {
                continue;
            }
            let leaves = south.next_power_of_two();
            self.tree.clear();
            self.tree.resize(2 * leaves, 0);
            for target in targets {
                let mut i = *target + leaves;
                self.tree[i] += 1;
                while i > 1 {
                    if i % 2 == 0 {
                        total += self.tree[i + 1];
                    }
                    i /= 2;
                    self.tree[i] += 1;
                }
            }
        }
        total
    }

    // Sorts a rank by `key` with every group contiguous, each group by its mean key.
    fn arrange(&mut self, r: usize, key: &[f64]) {
        let g = &mut *self.g;
        let Some(group) = &g.group else { return };
        let parent = &g.group_parent;
        let around = |v: usize| std::iter::successors(group[v], |&gr| parent[gr]);
        let layer = g.layer(r);
        for &v in &g.order[layer.clone()] {
            for gr in around(v) {
                self.groups[gr] = Members::default();
            }
        }
        for i in layer.clone() {
            let v = g.order[i];
            for gr in around(v) {
                let members = &mut self.groups[gr];
                if members.count == 0 {
                    members.first = i - layer.start;
                }
                members.sum += key[v];
                members.count += 1;
            }
        }
        #[derive(Clone, Copy)]
        enum Item {
            Node(usize),
            Group(usize),
        }
        let (groups, depth, pos) = (&self.groups, &self.depth, &g.pos);
        let rank_of = |item: Item| match item {
            Item::Node(v) => (key[v], pos[v]),
            Item::Group(gr) => (groups[gr].sum / groups[gr].count as f64, groups[gr].first),
        };
        // Compare siblings in their nearest common group.
        let siblings = |a: usize, b: usize| -> Ordering {
            let up = |item: &mut Item, group: &mut Option<usize>| {
                if let Some(gr) = *group {
                    *item = Item::Group(gr);
                    *group = parent[gr];
                }
            };
            let level = |group: Option<usize>| group.map_or(0, |gr| depth[gr]);
            let (mut ia, mut ib) = (Item::Node(a), Item::Node(b));
            let (mut ca, mut cb) = (group[a], group[b]);
            while level(ca) > level(cb) {
                up(&mut ia, &mut ca);
            }
            while level(cb) > level(ca) {
                up(&mut ib, &mut cb);
            }
            while ca != cb {
                up(&mut ia, &mut ca);
                up(&mut ib, &mut cb);
            }
            let ((va, fa), (vb, fb)) = (rank_of(ia), rank_of(ib));
            compare(va, vb).then(fa.cmp(&fb))
        };
        g.order[layer.clone()].sort_by(|&a, &b| siblings(a, b));
        for i in layer.clone() {
            g.pos[g.order[i]] = i - layer.start;
        }
    }

    fn pin(&self, v: usize) -> i32 {
        self.nodes.get(v).map_or(0, |node| node.pin)
    }

    // Moves the nodes of each rank towards the mean of their neighbours in the rank before it.
    fn sweep(&mut self, down: bool, bias_right: bool, bary: &mut [f64]) {
        let max_rank = self.g.max_rank;
        for step in 1..=max_rank {
            let (r, before) = if down { (step, step - 1) } else { (max_rank - step, max_rank - step + 1) };
            let g = &*self.g;
            if g.fixed[r] {
                continue;
            }
            let (list, other, dx) = if down { (&g.pred, &g.from, &g.from_dx) } else { (&g.succ, &g.to, &g.to_dx) };
            let layer = g.layer(r);
            let mut moving = Vec::with_capacity(layer.len());
            let mut slots = Vec::with_capacity(layer.len());
            for i in layer.clone() {
                let v = g.order[i];
                let edges = list.of(v);
                let pin = self.pin(v);
                if pin != 0 {
                    bary[v] = f64::from(pin) * 1e9;
                } else if edges.is_empty() {
                    // Preserve relative position when there are no neighbours in the adjacent rank.
                    let across = g.layer(before).len();
                    bary[v] = ((i - layer.start) * across) as f64 / layer.len() as f64;
                    continue;
                } else {
                    let mut sum = 0.0;
                    for &e in edges {
                        let u = other[e];
                        sum += g.pos[u] as f64;
                        if g.offsets && g.w[u] > 0.0 {
                            sum += dx[e] / g.w[u];
                        }
                    }
                    bary[v] = sum / edges.len() as f64;
                }
                moving.push(v);
                slots.push(i);
            }
            if g.group.is_some() {
                self.arrange(r, bary);
                continue;
            }
            moving.sort_by(|&a, &b| {
                let tie = g.pos[a].cmp(&g.pos[b]);
                compare(bary[a], bary[b]).then(if bias_right { tie.reverse() } else { tie })
            });
            let g = &mut *self.g;
            for (&i, v) in slots.iter().zip(moving) {
                g.order[i] = v;
                g.pos[v] = i - layer.start;
            }
        }
    }

    // How many pairs of nodes in one rank are not in the order they were given.
    fn out_of_order(&self) -> usize {
        let g = &*self.g;
        let inversions = |r: usize| {
            let layer = &g.order[g.layer(r)];
            let after = |(i, &v): (usize, &usize)| if v < g.real { layer[i + 1..].iter().filter(|&&w| w < v).count() } else { 0 };
            layer.iter().enumerate().map(after).sum::<usize>()
        };
        (0..=g.max_rank).map(inversions).sum()
    }

    // Crossings between a and b, assuming a is left of b.
    fn between(&self, a: usize, b: usize) -> usize {
        let g = &*self.g;
        let place = |u: usize, dx: f64| g.pos[u] as f64 + if g.offsets && g.w[u] > 0.0 { dx / g.w[u] } else { 0.0 };
        let up = |&e: &usize| place(g.from[e], g.from_dx[e]);
        let down = |&e: &usize| place(g.to[e], g.to_dx[e]);
        let crossed = |x: f64, others: &[usize], at: &dyn Fn(&usize) -> f64| others.iter().filter(|e| x > at(e)).count();
        let above: usize = g.pred.of(a).iter().map(|e| crossed(up(e), g.pred.of(b), &up)).sum();
        let below: usize = g.succ.of(a).iter().map(|e| crossed(down(e), g.succ.of(b), &down)).sum();
        above + below
    }

    // Adjacent swaps can remove crossings missed by barycenter sweeps.
    fn transpose(&mut self) {
        for _ in 0..8 {
            let mut improved = false;
            for r in 0..=self.g.max_rank {
                if self.g.fixed[r] {
                    continue;
                }
                let layer = self.g.layer(r);
                for i in layer.start + 1..layer.end {
                    let (a, b) = (self.g.order[i - 1], self.g.order[i]);
                    let apart = self.g.group.as_ref().is_some_and(|group| group[a] != group[b]);
                    if apart || self.pin(a) != self.pin(b) || self.between(b, a) >= self.between(a, b) {
                        continue;
                    }
                    self.g.order.swap(i - 1, i);
                    self.g.pos.swap(a, b);
                    improved = true;
                }
            }
            if !improved {
                break;
            }
        }
    }

    fn reduce(&mut self) -> (usize, usize) {
        let n = self.g.w.len();
        let grouped = self.g.group.is_some();
        let declared = self.count();
        let mut best = declared;
        if grouped {
            let at: Vec<f64> = self.g.pos.iter().map(|&p| p as f64).collect();
            for r in 0..=self.g.max_rank {
                self.arrange(r, &at);
            }
            best = self.count();
        }
        if best == 0 {
            return (0, declared);
        }
        // Require improvements over both the grouped and ungrouped starting orders.
        let start = best.min(declared);

        // The sweeps are run twice from the same start, going down first and going up first. They
        // often end with as few crossings either way but a different order, and then the one that
        // keeps more of the nodes in the order they were given is the less surprising.
        // Only for graphs small enough to be read node by node: a second run costs as much as the first.
        let small = n <= 600;
        let initial = self.g.order.clone();
        let mut bary = vec![0.0; n];
        let mut chosen = Vec::new();
        let mut chosen_out = 0;
        for attempt in 0..if small { 2 } else { 1 } {
            if attempt > 0 {
                self.g.order.clone_from(&initial);
                self.g.set_positions();
            }
            let mut found = start;
            let mut found_order = initial.clone();
            let mut stale = 0;
            for i in 0..MAX_SWEEPS {
                self.sweep((i + attempt) % 2 == 0, i % 4 >= 2, &mut bary);
                stale += 1;
                let c = self.count();
                if c < found {
                    found = c;
                    found_order.clone_from(&self.g.order);
                    stale = 1;
                }
                if found == 0 || stale >= 4 {
                    break;
                }
            }
            self.g.order.clone_from(&found_order);
            if small && found > 0 {
                self.g.set_positions();
                self.transpose();
                let c = self.count();
                if c < found {
                    found = c;
                    found_order.clone_from(&self.g.order);
                }
            }
            let out = if small { self.out_of_order() } else { 0 };
            if attempt == 0 || found < best || (found == best && out < chosen_out) {
                best = found;
                chosen = found_order;
                chosen_out = out;
            }
        }
        self.g.order.clone_from(&chosen);
        self.g.set_positions();
        // The retained grouped order may exceed the ungrouped threshold; recount it.
        if grouped {
            best = self.count();
        }

        // A drawing and its mirror image cross as often too. Of those two, likewise.
        let held = self.g.fixed[0] || self.g.fixed[self.g.max_rank] || self.nodes.iter().any(|node| node.pin != 0);
        if !small || held || chosen_out == 0 {
            return (best, declared);
        }
        for r in 0..=self.g.max_rank {
            let layer = self.g.layer(r);
            self.g.order[layer].reverse();
        }
        self.g.set_positions();
        if self.count() > best || self.out_of_order() >= chosen_out {
            self.g.order = chosen;
        }
        (best, declared)
    }
}
