//! World-space secondary rays. The flat hierarchy is independent of paint
//! and can survive camera moves while its input geometry stays fixed.
use super::{Surface, Triangle, texture};
use glam::{Vec2, Vec3};

struct Node {
    min: Vec3,
    max: Vec3,
    // Depth-first layout. A miss can skip the whole subtree.
    end: usize,
    first: usize,
    count: usize,
}

pub(super) struct Tree<'a> {
    pub world: &'a [Triangle],
    pub surfaces: &'a [Surface<'a>],
    index: &'a Index,
}
pub(super) struct Index {
    ids: Vec<usize>,
    nodes: Vec<Node>,
}

pub(super) struct Hit<'a> {
    pub distance: f32,
    pub normal: Vec3,
    pub uv: Vec2,
    pub surface: &'a Surface<'a>,
    pub color: Vec3,
}

impl Index {
    fn new(world: &[Triangle], surfaces: &[Surface<'_>]) -> Self {
        let ids = world
            .iter()
            .enumerate()
            .filter_map(|(i, t)| {
                let s = &surfaces[t.object];
                (s.opacity >= 1. && !s.particle).then_some(i)
            })
            .collect();
        let mut tree = Self {
            ids,
            nodes: Vec::new(),
        };
        if !tree.ids.is_empty() {
            tree.build(world, 0, tree.ids.len());
        }
        tree
    }

    fn build(&mut self, world: &[Triangle], first: usize, count: usize) {
        let (mut min, mut max) = (Vec3::splat(f32::INFINITY), Vec3::splat(f32::NEG_INFINITY));
        for &id in &self.ids[first..first + count] {
            for v in world[id].vertices {
                min = min.min(v.p);
                max = max.max(v.p);
            }
        }
        let index = self.nodes.len();
        self.nodes.push(Node {
            min,
            max,
            first,
            count,
            end: index + 1,
        });
        if count <= 6 {
            return;
        }
        let extent = max - min;
        let axis = if extent.x >= extent.y && extent.x >= extent.z {
            0
        } else if extent.y >= extent.z {
            1
        } else {
            2
        };
        let half = count / 2;
        let center = |i: usize| {
            let [a, b, c] = world[i].vertices;
            a.p[axis] + b.p[axis] + c.p[axis]
        };
        self.ids[first..first + count]
            .select_nth_unstable_by(half, |&a, &b| center(a).total_cmp(&center(b)));
        self.build(world, first, half);
        self.build(world, first + half, count - half);
        self.nodes[index].count = 0;
        self.nodes[index].end = self.nodes.len();
    }
}
impl<'a> Tree<'a> {
    pub fn new(
        world: &'a [Triangle],
        surfaces: &'a [Surface<'a>],
        index: &'a mut Option<Index>,
    ) -> Self {
        Self {
            world,
            surfaces,
            index: index.get_or_insert_with(|| Index::new(world, surfaces)),
        }
    }
    pub fn cast(&self, origin: Vec3, dir: Vec3, mut limit: f32, any: bool) -> Option<Hit<'a>> {
        // Finite reciprocals avoid 0 * infinity on axis-aligned slab boundaries.
        let inv = dir.map(|x| 1. / x.abs().max(1e-30).copysign(x));
        let mut best = None;
        let mut i = 0;
        while i < self.index.nodes.len() {
            let node = &self.index.nodes[i];
            let a = (node.min - origin) * inv;
            let b = (node.max - origin) * inv;
            if a.min(b).max_element().max(0.) > a.max(b).min_element().min(limit) {
                i = node.end;
                continue;
            }
            i += 1;
            for &id in &self.index.ids[node.first..node.first + node.count] {
                let tri = &self.world[id];
                let [a, b, c] = tri.vertices;
                let ab = b.p - a.p;
                let ac = c.p - a.p;
                let h = dir.cross(ac);
                let det = ab.dot(h);
                if det.abs() < 1e-14 {
                    continue;
                }
                let s = origin - a.p;
                let u = s.dot(h) / det;
                if !(0.0..=1.).contains(&u) {
                    continue;
                }
                let q = s.cross(ab);
                let v = dir.dot(q) / det;
                if v < 0. || u + v > 1. {
                    continue;
                }
                let distance = ac.dot(q) / det;
                if !(distance > 1e-6 && distance < limit) {
                    continue;
                }
                let surface = &self.surfaces[tri.object];
                let w = 1. - u - v;
                let uv = a.uv * w + b.uv * u + c.uv * v;
                let mut color = Vec3::ONE;
                if let Some(map) = surface.texture {
                    let tex = texture(map, uv);
                    if tex.w < 0.5 {
                        continue;
                    }
                    color = tex.truncate();
                }
                let n = (a.n * w + b.n * u + c.n * v).normalize_or_zero();
                best = Some(Hit {
                    distance,
                    normal: if n.dot(dir) > 0. { -n } else { n },
                    uv,
                    surface,
                    color,
                });
                if any {
                    return best;
                }
                limit = distance;
            }
        }
        best
    }
}
