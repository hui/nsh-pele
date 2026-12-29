use super::{Adjacent, Kind, LEdge, LNode};

/// Reverses the edges that close a cycle, found by depth-first search in declaration order.
pub fn orient(nodes: &[LNode], edges: &mut [LEdge]) {
    #[derive(Clone, Copy, PartialEq)]
    enum State {
        New,
        Open,
        Done,
    }
    for e in edges.iter_mut() {
        e.reversed = nodes[e.head].kind == Kind::StartPort || nodes[e.tail].kind == Kind::EndPort;
    }
    let out = Adjacent::new(nodes.len(), edges.len(), |i| (!edges[i].reversed).then_some(edges[i].tail));
    let mut state = vec![State::New; nodes.len()];
    let mut cursor = vec![0; nodes.len()];
    let mut stack = Vec::new();
    for root in 0..nodes.len() {
        if state[root] != State::New {
            continue;
        }
        stack.push(root);
        state[root] = State::Open;
        while let Some(&v) = stack.last() {
            let Some(&ei) = out.of(v).get(cursor[v]) else {
                state[v] = State::Done;
                stack.pop();
                continue;
            };
            cursor[v] += 1;
            let w = edges[ei].head;
            match state[w] {
                State::Open => edges[ei].reversed = true,
                State::New => {
                    state[w] = State::Open;
                    stack.push(w);
                }
                State::Done => {}
            }
        }
    }
}

/// Gives every node its rank. An edge spans at least `step` ranks.
pub fn rank(nodes: &mut [LNode], edges: &[LEdge], step: i32) {
    let n = nodes.len();
    let ends: Vec<(usize, usize)> = edges.iter().map(LEdge::down).collect();
    let len: Vec<i32> = edges.iter().map(|e| e.minlen.max(1) * step).collect();
    let outs = Adjacent::new(n, edges.len(), |i| Some(ends[i].0));
    let ins = Adjacent::new(n, edges.len(), |i| Some(ends[i].1));

    // Start ports go above every node later, so they don't push their targets down a rank.
    let mut r: Vec<i32> = nodes.iter().map(|node| if node.kind == Kind::StartPort { -step } else { 0 }).collect();
    let mut waiting: Vec<usize> = (0..n).map(|v| ins.of(v).len()).collect();
    let mut topo: Vec<usize> = (0..n).filter(|&v| waiting[v] == 0).collect();
    let mut q = 0;
    while let Some(&v) = topo.get(q) {
        q += 1;
        for &ei in outs.of(v) {
            let w = ends[ei].1;
            r[w] = r[w].max(r[v] + len[ei]);
            waiting[w] -= 1;
            if waiting[w] == 0 {
                topo.push(w);
            }
        }
    }

    // Longest-path ranking leaves loosely attached nodes far from their neighbours.
    // Move each node toward the side that has more edges.
    for _ in 0..8 {
        let mut changed = false;
        for &v in topo.iter().rev() {
            let (above, below) = (ins.of(v), outs.of(v));
            let next = if below.len() > above.len() {
                below.iter().map(|&ei| r[ends[ei].1] - len[ei]).min()
            } else if above.len() > below.len() {
                above.iter().map(|&ei| r[ends[ei].0] + len[ei]).max()
            } else {
                None
            };
            if let Some(next) = next.filter(|&next| next != r[v]) {
                r[v] = next;
                changed = true;
            }
        }
        if !changed {
            break;
        }
    }

    let is_port = |kind: Kind| matches!(kind, Kind::StartPort | Kind::EndPort);
    let inner = || nodes.iter().zip(&r).filter(|(node, _)| !is_port(node.kind)).map(|(_, &r)| r);
    let mut min = inner().min().unwrap_or(0);
    let max = inner().max().unwrap_or(0);
    let start = min - step;
    if nodes.iter().any(|node| node.kind == Kind::StartPort) {
        min = start;
    }
    for (node, &r) in nodes.iter_mut().zip(&r) {
        let r = match node.kind {
            Kind::StartPort => start,
            Kind::EndPort => max + step,
            _ => r,
        };
        node.rank = (r - min) as usize;
    }
}
