//! Host-side scene graph: handles, parenting, transforms. The wasm32
//! backend mirrors the same operations onto `three_rs_wasm::scene::Scene`.

use std::collections::HashMap;

use crate::coords::yaw_to_quaternion;
use crate::math::{Quat, Vec3};

/// Stable handle into a [`SceneGraph`].
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct NodeId(u32);

impl NodeId {
    /// Raw index, for GPU maps.
    #[must_use]
    pub const fn index(self) -> u32 {
        self.0
    }
}

/// Local pose of a node.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Transform {
    /// Translation, three-rs Y-up.
    pub position: Vec3,
    /// Scale.
    pub scale: Vec3,
    /// Rotation.
    pub rotation: Quat,
    /// When false the node is skipped by a renderer.
    pub visible: bool,
}

impl Default for Transform {
    fn default() -> Self {
        Self {
            position: Vec3::ZERO,
            scale: Vec3::ONE,
            rotation: Quat::IDENTITY,
            visible: true,
        }
    }
}

impl Transform {
    /// Pose with yaw around +Y.
    #[must_use]
    pub fn with_yaw(position: Vec3, scale: Vec3, yaw: f64) -> Self {
        Self {
            position,
            scale,
            rotation: Quat::from_rotation_y(yaw),
            visible: true,
        }
    }

    /// Pose facing a game yaw (`face` 0 looks along +game x).
    #[must_use]
    pub fn facing(position: Vec3, face: f64) -> Self {
        Self {
            position,
            scale: Vec3::ONE,
            rotation: yaw_to_quaternion(face),
            visible: true,
        }
    }
}

/// What a node is.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum NodeKind {
    /// Empty parent.
    Group,
    /// Mesh leaf. Geometry / material live on the GPU backend.
    Mesh,
    /// Perspective camera.
    Camera,
    /// Light.
    Light,
}

/// Scene graph errors.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SceneError {
    /// Handle is unknown or already disposed.
    Missing(NodeId),
    /// Parenting `child` under `parent` would cycle.
    Cycle {
        /// Proposed parent.
        parent: NodeId,
        /// Proposed child.
        child: NodeId,
    },
}

impl std::fmt::Display for SceneError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Missing(id) => write!(f, "scene node {} is missing", id.0),
            Self::Cycle { parent, child } => {
                write!(
                    f,
                    "adding node {} under {} would cycle the scene graph",
                    child.0, parent.0
                )
            }
        }
    }
}

impl std::error::Error for SceneError {}

#[derive(Clone, Debug)]
struct Node {
    kind: NodeKind,
    name: String,
    transform: Transform,
    parent: Option<NodeId>,
    children: Vec<NodeId>,
}

/// Arena scene graph with cycle checks.
#[derive(Clone, Debug, Default)]
pub struct SceneGraph {
    nodes: Vec<Option<Node>>,
    roots: Vec<NodeId>,
    names: HashMap<String, NodeId>,
}

impl SceneGraph {
    /// Empty graph.
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    /// Insert a root node.
    pub fn insert(&mut self, kind: NodeKind) -> NodeId {
        let id = NodeId(self.nodes.len() as u32);
        self.nodes.push(Some(Node {
            kind,
            name: String::new(),
            transform: Transform::default(),
            parent: None,
            children: Vec::new(),
        }));
        self.roots.push(id);
        id
    }

    /// Borrow a live node.
    ///
    /// # Errors
    ///
    /// [`SceneError::Missing`] when `id` is unknown or disposed.
    pub fn kind(&self, id: NodeId) -> Result<&NodeKind, SceneError> {
        Ok(&self.node(id)?.kind)
    }

    /// Set the debug name. Replaces any previous node with the same name.
    ///
    /// # Errors
    ///
    /// [`SceneError::Missing`] when `id` is unknown or disposed.
    pub fn set_name(&mut self, id: NodeId, name: impl Into<String>) -> Result<(), SceneError> {
        let name = name.into();
        if !name.is_empty() {
            if let Some(owner) = self.names.get(&name).copied() {
                if owner != id {
                    self.node_mut(owner)?.name.clear();
                }
            }
        }
        let previous = self.node(id)?.name.clone();
        if !previous.is_empty() {
            self.unmap_name(id, &previous);
        }
        self.node_mut(id)?.name = name.clone();
        if !name.is_empty() {
            self.names.insert(name, id);
        }
        Ok(())
    }

    /// Look up a named node.
    #[must_use]
    pub fn named(&self, name: &str) -> Option<NodeId> {
        self.names.get(name).copied()
    }

    /// Replace the local transform.
    ///
    /// # Errors
    ///
    /// [`SceneError::Missing`] when `id` is unknown or disposed.
    pub fn set_transform(&mut self, id: NodeId, transform: Transform) -> Result<(), SceneError> {
        self.node_mut(id)?.transform = transform;
        Ok(())
    }

    /// Read the local transform.
    ///
    /// # Errors
    ///
    /// [`SceneError::Missing`] when `id` is unknown or disposed.
    pub fn transform(&self, id: NodeId) -> Result<Transform, SceneError> {
        Ok(self.node(id)?.transform)
    }

    /// Parent `child` under `parent`. Detaches `child` from its previous parent.
    ///
    /// # Errors
    ///
    /// [`SceneError::Missing`] or [`SceneError::Cycle`].
    pub fn add(&mut self, parent: NodeId, child: NodeId) -> Result<(), SceneError> {
        self.node(parent)?;
        self.node(child)?;
        if parent == child || self.is_ancestor(child, parent)? {
            return Err(SceneError::Cycle { parent, child });
        }
        self.detach(child)?;
        self.node_mut(child)?.parent = Some(parent);
        self.node_mut(parent)?.children.push(child);
        Ok(())
    }

    /// Dispose `root` and every descendant.
    ///
    /// # Errors
    ///
    /// [`SceneError::Missing`] when `root` is unknown or already disposed.
    pub fn dispose(&mut self, root: NodeId) -> Result<(), SceneError> {
        let children = self.node(root)?.children.clone();
        for child in children {
            self.dispose(child)?;
        }
        self.detach(root)?;
        if let Some(node) = self.nodes.get_mut(root.0 as usize) {
            if let Some(live) = node.take() {
                if !live.name.is_empty() {
                    self.unmap_name(root, &live.name);
                }
            }
        }
        Ok(())
    }

    /// Live node count.
    #[must_use]
    pub fn len(&self) -> usize {
        self.nodes.iter().filter(|node| node.is_some()).count()
    }

    /// True when no node is live.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.len() == 0
    }

    fn node(&self, id: NodeId) -> Result<&Node, SceneError> {
        self.nodes
            .get(id.0 as usize)
            .and_then(|node| node.as_ref())
            .ok_or(SceneError::Missing(id))
    }

    fn node_mut(&mut self, id: NodeId) -> Result<&mut Node, SceneError> {
        self.nodes
            .get_mut(id.0 as usize)
            .and_then(|node| node.as_mut())
            .ok_or(SceneError::Missing(id))
    }

    fn unmap_name(&mut self, id: NodeId, name: &str) {
        if self.names.get(name) == Some(&id) {
            self.names.remove(name);
        }
    }

    fn detach(&mut self, child: NodeId) -> Result<(), SceneError> {
        let parent = self.node(child)?.parent;
        if let Some(parent) = parent {
            self.node_mut(parent)?.children.retain(|id| *id != child);
            self.node_mut(child)?.parent = None;
        } else {
            self.roots.retain(|id| *id != child);
        }
        Ok(())
    }

    fn is_ancestor(&self, ancestor: NodeId, mut node: NodeId) -> Result<bool, SceneError> {
        loop {
            if node == ancestor {
                return Ok(true);
            }
            match self.node(node)?.parent {
                Some(parent) => node = parent,
                None => return Ok(false),
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn add_parents_a_mesh_under_a_group() {
        let mut scene = SceneGraph::new();
        let group = scene.insert(NodeKind::Group);
        let mesh = scene.insert(NodeKind::Mesh);
        scene.add(group, mesh).expect("parent");
        scene
            .set_transform(mesh, Transform::facing(Vec3::new(1.0, 0.8, 2.0), 0.0))
            .expect("pose");
        assert_eq!(scene.transform(mesh).expect("mesh").position.x, 1.0);
        assert_eq!(scene.len(), 2);
    }

    #[test]
    fn add_rejects_a_cycle() {
        let mut scene = SceneGraph::new();
        let a = scene.insert(NodeKind::Group);
        let b = scene.insert(NodeKind::Group);
        scene.add(a, b).expect("a -> b");
        assert_eq!(
            scene.add(b, a),
            Err(SceneError::Cycle {
                parent: b,
                child: a
            })
        );
    }

    #[test]
    fn dispose_removes_descendants_and_names() {
        let mut scene = SceneGraph::new();
        let group = scene.insert(NodeKind::Group);
        let mesh = scene.insert(NodeKind::Mesh);
        scene.add(group, mesh).expect("parent");
        scene.set_name(group, "pit.0.0").expect("name");
        scene.dispose(group).expect("dispose");
        assert!(scene.is_empty());
        assert_eq!(scene.named("pit.0.0"), None);
        assert_eq!(scene.kind(mesh), Err(SceneError::Missing(mesh)));
    }

    #[test]
    fn disposing_a_former_name_owner_keeps_the_current_mapping() {
        let mut scene = SceneGraph::new();
        let first = scene.insert(NodeKind::Group);
        let second = scene.insert(NodeKind::Group);
        scene.set_name(first, "pit").expect("first name");
        scene.set_name(second, "pit").expect("reuse name");
        assert_eq!(scene.named("pit"), Some(second));
        scene.dispose(first).expect("dispose former owner");
        assert_eq!(scene.named("pit"), Some(second));
    }
}
