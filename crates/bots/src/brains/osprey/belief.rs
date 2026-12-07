//! Where the opponent can be: a probability mass over coarse cells of the
//! baked navigation graph, spread at running speed, erased wherever the bot
//! is looking and can see, and reseeded from spawn rules after every death.

use std::collections::HashMap;

use sim::ClientId;

use crate::nav::NavGraph;
use crate::query::{SightSample, WorldQuery};

const CELL_XY: f32 = 128.0;
const CELL_Z: f32 = 96.0;
/// Height of the probe point above a cell's floor: a standing chest.
const PROBE_Z: f32 = 48.0;
const SIGHT_RANGE: f32 = 5900.0;

/// `mp_dm_spawn` origins of `mp_rust`, read from the map's entity string.
const RUST_DM_SPAWNS: [[f32; 3]; 17] = [
    [1001.0, -218.5, -231.5],
    [1010.0, 862.0, -219.5],
    [-122.0, 38.0, -235.5],
    [1629.5, -212.5, -210.0],
    [1630.0, 1067.5, -219.5],
    [1631.0, 1800.0, -210.0],
    [1631.0, 757.5, -221.5],
    [-264.5, 910.5, -213.5],
    [-266.0, 1506.0, -227.5],
    [426.0, 926.0, -227.5],
    [-458.0, -213.5, -206.0],
    [-459.0, 1797.5, -231.5],
    [519.0, 562.5, -231.5],
    [555.0, 13.0, -210.0],
    [718.0, 926.0, -195.5],
    [740.5, 1807.0, -213.5],
    [954.0, 550.0, -235.5],
];

/// FFA spawn scoring: the spawn system wants this far from every enemy and
/// penalises anything closer than the bad distance.
const SPAWN_IDEAL: f32 = 1600.0;
const SPAWN_BAD: f32 = 1200.0;

#[derive(Debug)]
pub struct Cells {
    pub pos: Vec<[f32; 3]>,
    pub nbrs: Vec<Vec<u16>>,
    /// Cells of the known spawn points, with the spawn origin.
    pub spawns: Vec<(u16, [f32; 3])>,
    /// Cells whose navigation component has no route into the open map.
    pub stranded: Vec<bool>,
    pub stranded_comps: std::collections::HashSet<u16>,
}

impl Cells {
    pub fn build(graph: &NavGraph) -> Self {
        let matched = RUST_DM_SPAWNS
            .iter()
            .filter(|s| graph.nodes.iter().any(|n| dist3(*n, **s) < 64.0))
            .count();
        let known_map = matched >= 12;
        let (lo, hi) = if known_map {
            bounds(RUST_DM_SPAWNS.iter().copied(), 64.0)
        } else {
            bounds(graph.nodes.iter().copied(), 1.0)
        };
        let mut key_cell: HashMap<(i32, i32, i32, u16), u16> = HashMap::new();
        let mut node_cell = vec![u16::MAX; graph.nodes.len()];
        let mut members: Vec<Vec<usize>> = Vec::new();
        for (i, n) in graph.nodes.iter().enumerate() {
            if n[0] < lo[0] || n[0] > hi[0] || n[1] < lo[1] || n[1] > hi[1] {
                continue;
            }
            let key = (
                ((n[0] - lo[0]) / CELL_XY) as i32,
                ((n[1] - lo[1]) / CELL_XY) as i32,
                (n[2] / CELL_Z).floor() as i32,
                graph.component[i],
            );
            let id = *key_cell.entry(key).or_insert_with(|| {
                members.push(Vec::new());
                (members.len() - 1) as u16
            });
            members[id as usize].push(i);
            node_cell[i] = id;
        }
        let mut pos = Vec::with_capacity(members.len());
        let mut comp = Vec::with_capacity(members.len());
        for m in &members {
            let mut mean = [0.0f32; 3];
            for &i in m {
                for k in 0..3 {
                    mean[k] += graph.nodes[i][k] / m.len() as f32;
                }
            }
            let rep = *m
                .iter()
                .min_by(|a, b| {
                    dist3(graph.nodes[**a], mean).total_cmp(&dist3(graph.nodes[**b], mean))
                })
                .expect("a cell has members");
            pos.push(graph.nodes[rep]);
            comp.push(graph.component[rep]);
        }
        let n = pos.len();
        let mut nbrs: Vec<Vec<u16>> = vec![Vec::new(); n];
        let link = |a: u16, b: u16, nbrs: &mut Vec<Vec<u16>>| {
            if a != b && !nbrs[a as usize].contains(&b) {
                nbrs[a as usize].push(b);
                nbrs[b as usize].push(a);
            }
        };
        for (a, edges) in graph.adj.iter().enumerate() {
            let ca = node_cell[a];
            if ca == u16::MAX {
                continue;
            }
            for e in edges {
                let cb = node_cell[e.to as usize];
                if cb != u16::MAX {
                    link(ca, cb, &mut nbrs);
                }
            }
        }
        // Gaps the bake did not walk (doors, low sills) still let a player
        // through, so neighbouring floors at the same height also connect.
        for a in 0..n {
            for b in a + 1..n {
                if dist_xy(pos[a], pos[b]) <= CELL_XY * 1.5 && (pos[a][2] - pos[b][2]).abs() <= 40.0
                {
                    link(a as u16, b as u16, &mut nbrs);
                }
            }
        }
        let mut comp_count: HashMap<u16, usize> = HashMap::new();
        for c in &comp {
            *comp_count.entry(*c).or_default() += 1;
        }
        let main_comp = comp_count
            .into_iter()
            .max_by_key(|(c, k)| (*k, std::cmp::Reverse(*c)))
            .map_or(0, |(c, _)| c);
        // Components that reach the open map along directed edges.
        let mut reaches = std::collections::HashSet::from([main_comp]);
        loop {
            let before = reaches.len();
            for (a, edges) in graph.adj.iter().enumerate() {
                let ca = graph.component[a];
                if !reaches.contains(&ca)
                    && edges
                        .iter()
                        .any(|e| reaches.contains(&graph.component[e.to as usize]))
                {
                    reaches.insert(ca);
                }
            }
            if reaches.len() == before {
                break;
            }
        }
        let stranded = comp.iter().map(|c| !reaches.contains(c)).collect();
        let stranded_comps = comp
            .iter()
            .copied()
            .filter(|c| !reaches.contains(c))
            .collect();
        let mut cells = Self {
            pos,
            nbrs,
            spawns: Vec::new(),
            stranded,
            stranded_comps,
        };
        if known_map {
            cells.spawns = RUST_DM_SPAWNS
                .iter()
                .filter_map(|s| cells.cell_of(*s).map(|c| (c, *s)))
                .collect();
        }
        cells
    }

    pub fn len(&self) -> usize {
        self.pos.len()
    }

    /// The cell whose floor is nearest to a pair of feet, same floor first.
    pub fn cell_of(&self, feet: [f32; 3]) -> Option<u16> {
        let mut best: Option<(u16, f32)> = None;
        for (i, p) in self.pos.iter().enumerate() {
            let dz = p[2] - feet[2];
            let score = dist_xy(*p, feet).powi(2) + 4.0 * dz * dz;
            if best.is_none_or(|(_, s)| score < s) {
                best = Some((i as u16, score));
            }
        }
        best.filter(|(_, s)| *s < 400.0 * 400.0).map(|(c, _)| c)
    }

    pub fn probe_point(&self, cell: u16) -> [f32; 3] {
        let p = self.pos[cell as usize];
        [p[0], p[1], p[2] + PROBE_Z]
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Vis {
    Unknown,
    Seen,
    Hidden,
}

#[derive(Debug)]
pub struct Belief {
    pub p: Vec<f32>,
    vis: Vec<u8>,
    n: usize,
}

impl Belief {
    pub fn new(cells: &Cells) -> Self {
        let n = cells.len();
        let mut b = Self {
            p: vec![0.0; n],
            vis: vec![0; n * n],
            n,
        };
        b.spawn_uniform(cells);
        b
    }

    pub fn vis(&self, a: u16, b: u16) -> Vis {
        if a == b {
            return Vis::Seen;
        }
        match self.vis[a as usize * self.n + b as usize] {
            1 => Vis::Seen,
            2 => Vis::Hidden,
            _ => Vis::Unknown,
        }
    }

    fn set_vis(&mut self, a: u16, b: u16, seen: bool) {
        let v = if seen { 1 } else { 2 };
        self.vis[a as usize * self.n + b as usize] = v;
        self.vis[b as usize * self.n + a as usize] = v;
    }

    pub fn total(&self) -> f32 {
        self.p.iter().sum()
    }

    fn normalize(&mut self, cells: &Cells) {
        let t = self.total();
        if t <= 1e-9 || !t.is_finite() {
            self.uniform(cells);
            return;
        }
        for v in &mut self.p {
            *v /= t;
        }
    }

    pub fn uniform(&mut self, cells: &Cells) {
        let n = cells.len().max(1) as f32;
        for v in &mut self.p {
            *v = 1.0 / n;
        }
    }

    pub fn spawn_uniform(&mut self, cells: &Cells) {
        if cells.spawns.is_empty() {
            self.uniform(cells);
            return;
        }
        self.p.iter_mut().for_each(|v| *v = 0.0);
        for (c, _) in &cells.spawns {
            self.p[*c as usize] += 1.0;
        }
        self.normalize(cells);
    }

    /// The opponent is exactly here.
    pub fn collapse(&mut self, cell: u16) {
        self.p.iter_mut().for_each(|v| *v = 0.0);
        self.p[cell as usize] = 1.0;
    }

    /// One step of running-speed spread to neighbouring cells.
    pub fn diffuse(&mut self, cells: &Cells, alpha: f32) {
        let mut next: Vec<f32> = self.p.iter().map(|v| v * (1.0 - alpha)).collect();
        for (c, nb) in cells.nbrs.iter().enumerate() {
            let m = self.p[c];
            if m <= 0.0 {
                continue;
            }
            if nb.is_empty() {
                next[c] += m * alpha;
                continue;
            }
            let share = m * alpha / nb.len() as f32;
            for n in nb {
                next[*n as usize] += share;
            }
        }
        self.p = next;
        self.normalize(cells);
    }

    /// Erase the mass the sensor just looked at and found empty.
    pub fn clear_view(&mut self, cells: &Cells, me: u16, eye: [f32; 3], forward: [f32; 3]) {
        let cos_half = 40.0f32.to_radians().cos();
        for c in 0..cells.len() {
            if self.p[c] <= 0.0 || self.vis(me, c as u16) != Vis::Seen {
                continue;
            }
            let t = cells.probe_point(c as u16);
            if in_cone(eye, t, forward, cos_half) {
                self.p[c] *= 0.06;
            }
        }
        self.normalize(cells);
    }

    /// Fill the visibility table from `me`, most probable cells first.
    pub fn probe(
        &mut self,
        cells: &Cells,
        world: &mut dyn WorldQuery,
        me: u16,
        eye: [f32; 3],
        ignore: ClientId,
        max: u32,
    ) {
        let mut order: Vec<u16> = (0..cells.len() as u16)
            .filter(|c| self.vis(me, *c) == Vis::Unknown)
            .collect();
        if order.is_empty() {
            return;
        }
        order.sort_by(|a, b| self.p[*b as usize].total_cmp(&self.p[*a as usize]));
        for c in order.into_iter().take(max as usize) {
            let t = cells.probe_point(c);
            if dist3(eye, t) > SIGHT_RANGE {
                self.set_vis(me, c, false);
                continue;
            }
            match world.sight_ray(eye, t, ignore) {
                Ok(SightSample::Clear | SightSample::HitPlayer { .. }) => self.set_vis(me, c, true),
                Ok(_) => self.set_vis(me, c, false),
                Err(_) => return,
            }
        }
    }

    /// The opponent was just shot dead by a bot standing at `me`: it comes
    /// back at the spawn the FFA rules score best against that position.
    pub fn respawn_from(&mut self, cells: &Cells, me: [f32; 3], me_cell: Option<u16>) {
        if cells.spawns.is_empty() {
            self.uniform(cells);
            return;
        }
        self.p.iter_mut().for_each(|v| *v = 0.0);
        for (c, s) in &cells.spawns {
            let d = dist3(*s, me);
            let mut w = (SPAWN_IDEAL - (d - SPAWN_IDEAL).abs()) / SPAWN_IDEAL;
            if d < SPAWN_BAD {
                w -= 2.0 * (SPAWN_BAD - d) / SPAWN_BAD;
            }
            if me_cell.is_some_and(|m| self.vis(m, *c) == Vis::Seen) {
                w -= 1.0;
            }
            self.p[*c as usize] += (w * 6.0).exp();
        }
        self.normalize(cells);
    }

    /// The bot itself just respawned at `spawn` after dying at `death`: the
    /// spawn rules placed it far from the opponent, who last saw the body.
    pub fn after_own_death(&mut self, cells: &Cells, spawn: [f32; 3], death: Option<[f32; 3]>) {
        let spawn_cell = cells.cell_of(spawn);
        let death_cell = death.and_then(|d| cells.cell_of(d));
        for c in 0..cells.len() {
            let pos = cells.pos[c];
            let d = dist3(pos, spawn);
            let mut w = (-((d - SPAWN_IDEAL) / 700.0).powi(2)).exp();
            if d < SPAWN_BAD {
                w *= 0.3;
            }
            if let Some(dc) = death_cell {
                w *= match self.vis(dc, c as u16) {
                    Vis::Seen => 3.0,
                    Vis::Unknown => 1.0,
                    Vis::Hidden => 0.4,
                };
            }
            if spawn_cell.is_some_and(|s| self.vis(s, c as u16) == Vis::Seen) {
                w *= 0.5;
            }
            self.p[c] = w;
        }
        self.normalize(cells);
    }

    /// A hit from a known bearing: the shooter is along that line, somewhere
    /// the bot could be seen from.
    pub fn shot_from(&mut self, cells: &Cells, me: u16, eye: [f32; 3], yaw: f32) {
        let mut hit = false;
        for c in 0..cells.len() {
            let t = cells.pos[c];
            let bearing = (t[1] - eye[1]).atan2(t[0] - eye[0]).to_degrees();
            let off = angle_diff(bearing, yaw).abs();
            if off <= 15.0 && self.vis(me, c as u16) != Vis::Hidden {
                self.p[c] += 4.0 * (1.0 - off / 20.0);
                hit = true;
            }
        }
        if hit {
            self.normalize(cells);
        }
    }
}

pub fn in_cone(eye: [f32; 3], t: [f32; 3], forward: [f32; 3], cos_half: f32) -> bool {
    let d = [t[0] - eye[0], t[1] - eye[1], t[2] - eye[2]];
    let len = (d[0] * d[0] + d[1] * d[1] + d[2] * d[2]).sqrt();
    if len < 1.0 || len > SIGHT_RANGE {
        return false;
    }
    (d[0] * forward[0] + d[1] * forward[1] + d[2] * forward[2]) / len >= cos_half
}

pub fn angle_diff(a: f32, b: f32) -> f32 {
    let mut d = (a - b) % 360.0;
    if d > 180.0 {
        d -= 360.0;
    } else if d < -180.0 {
        d += 360.0;
    }
    d
}

pub fn dist3(a: [f32; 3], b: [f32; 3]) -> f32 {
    ((a[0] - b[0]).powi(2) + (a[1] - b[1]).powi(2) + (a[2] - b[2]).powi(2)).sqrt()
}

pub fn dist_xy(a: [f32; 3], b: [f32; 3]) -> f32 {
    ((a[0] - b[0]).powi(2) + (a[1] - b[1]).powi(2)).sqrt()
}

fn bounds(points: impl Iterator<Item = [f32; 3]>, pad: f32) -> ([f32; 2], [f32; 2]) {
    let mut lo = [f32::MAX; 2];
    let mut hi = [f32::MIN; 2];
    for p in points {
        for k in 0..2 {
            lo[k] = lo[k].min(p[k] - pad);
            hi[k] = hi[k].max(p[k] + pad);
        }
    }
    (lo, hi)
}
