//! Immutable glTF data shared by frame workers, in glTF coordinates.
pub struct Rig {
    pub nodes: Vec<Pose>,
    /// Node and parent in traversal order.
    pub order: Vec<(usize, Option<usize>)>,
    pub root: usize,
    pub joints: Vec<(usize, [[f32; 4]; 4])>,
    pub weights: Vec<([u16; 4], [f32; 4])>,
    pub animations: std::sync::Arc<Vec<Vec<Channel>>>,
}
#[derive(Clone, Copy, Default)]
pub struct Pose {
    pub translation: [f32; 3],
    pub rotation: [f32; 4],
    pub scale: [f32; 3],
}
pub struct Channel {
    pub node: usize,
    pub times: Vec<f32>,
    pub step: bool,
    pub values: Keys,
}
pub enum Keys {
    Translation(Vec<[f32; 3]>),
    Rotation(Vec<[f32; 4]>),
    Scale(Vec<[f32; 3]>),
}
