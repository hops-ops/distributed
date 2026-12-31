//! Compile the dependency chain for a view. A resource has one producer.
//! A pass can read earlier versions of an image by giving each version a
//! different name. Compile once when a view's resources or features change.

use std::fmt;

/// What storage should hold an output?
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Storage<D> {
    /// Persistent history or a target owned by the renderer or the display.
    Owned,
    /// Borrow a compatible slot until the last consumer of this version.
    /// The descriptor must include all compatibility requirements.
    Temporary(D),
}

/// Declared reads and writes for a scheduled step.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Step<P, R, D> {
    /// Identifies which implementation the backend should run.
    pub pass: P,
    /// Resource names consumed by this step.
    pub reads: Vec<R>,
    /// Resource names and required storage.
    pub writes: Vec<(R, Storage<D>)>,
}

/// Dependencies for one view. Steps can be declared in any order.
#[derive(Clone, Debug)]
pub struct Graph<P, R, D> {
    inputs: Vec<R>,
    steps: Vec<Step<P, R, D>>,
}

/// Why a view cannot be scheduled.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum GraphError<P, R> {
    /// A pass identity was reused.
    DuplicatePass(P),
    /// Two sources claim the same image.
    DuplicateWrite(R),
    /// No producer or external input.
    Missing(R),
    /// A dependency reaches a pass that is still waiting on its inputs.
    Cycle(P),
}

impl<P: fmt::Debug, R: fmt::Debug> fmt::Display for GraphError<P, R> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::DuplicatePass(p) => write!(f, "duplicate pass {p:?}"),
            Self::DuplicateWrite(r) => write!(f, "multiple writers for {r:?}"),
            Self::Missing(r) => write!(f, "missing producer for {r:?}"),
            Self::Cycle(p) => write!(f, "dependency cycle at {p:?}"),
        }
    }
}

impl<P: fmt::Debug, R: fmt::Debug> std::error::Error for GraphError<P, R> {}

/// Lifetime of an intermediate image, in inclusive schedule indices.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Lifetime<R> {
    /// A logical image, before assigning storage.
    pub name: R,
    /// Index into [Plan::slots].
    pub slot: usize,
    /// Producer index.
    pub first: usize,
    /// Last read. Equal to the number of steps for an exported image.
    pub last: usize,
}

/// Executable steps with unreachable passes removed. Backends allocate one
/// target per slot, even when several logical images share a slot.
#[derive(Clone, Debug)]
pub struct Plan<P, R, D> {
    steps: Vec<Step<P, R, D>>,
    slots: Vec<D>,
    lifetimes: Vec<Lifetime<R>>,
}

impl<P, R: Eq, D> Plan<P, R, D> {
    /// Dependency order, stable for the same declarations and outputs.
    pub fn steps(&self) -> &[Step<P, R, D>] {
        &self.steps
    }

    /// Physical transient target descriptors.
    pub fn slots(&self) -> &[D] {
        &self.slots
    }

    /// Which temporary images share storage.
    pub fn lifetimes(&self) -> &[Lifetime<R>] {
        &self.lifetimes
    }

    /// Storage for a temporary image. Owned and unused images have no slot.
    pub fn slot(&self, name: R) -> Option<usize> {
        self.lifetimes
            .iter()
            .find(|l| l.name == name)
            .map(|l| l.slot)
    }
}

impl<P: Copy + Eq, R: Copy + Eq, D: Copy + Eq> Graph<P, R, D> {
    /// State available before this frame, e.g. the previous depth pyramid.
    pub fn new(inputs: &[R]) -> Self {
        Self {
            inputs: inputs.to_vec(),
            steps: vec![],
        }
    }

    /// Add a step. A read of an image ties its producer to this step.
    pub fn add(&mut self, pass: P, reads: &[R], writes: &[(R, Storage<D>)]) {
        self.steps.push(Step {
            pass,
            reads: reads.to_vec(),
            writes: writes.to_vec(),
        });
    }

    /// Schedule just the work that contributes to the requested outputs.
    ///
    /// # Errors
    /// Reports duplicate names and unsatisfied or cyclic dependencies.
    pub fn compile(&self, outputs: &[R]) -> Result<Plan<P, R, D>, GraphError<P, R>> {
        let mut written = self.inputs.clone();
        for (i, step) in self.steps.iter().enumerate() {
            if self.steps[..i].iter().any(|s| s.pass == step.pass) {
                return Err(GraphError::DuplicatePass(step.pass));
            }
            for &(image, _) in &step.writes {
                if written.contains(&image) {
                    return Err(GraphError::DuplicateWrite(image));
                }
                written.push(image);
            }
        }
        let mut ordered = Vec::new();
        let mut visiting = vec![false; self.steps.len()];
        for &image in outputs {
            self.include(image, &mut visiting, &mut ordered)?;
        }

        let steps: Vec<_> = ordered.into_iter().map(|i| self.steps[i].clone()).collect();
        let mut lifetimes = Vec::new();
        let mut slots = Vec::new();
        let mut ends = Vec::new();
        for (first, step) in steps.iter().enumerate() {
            for &(name, storage) in &step.writes {
                let Storage::Temporary(desc) = storage else {
                    continue;
                };
                let last = if outputs.contains(&name) {
                    steps.len()
                } else {
                    steps
                        .iter()
                        .rposition(|s| s.reads.contains(&name))
                        .unwrap_or(first)
                };
                // Strict inequality keeps a pass from sampling its own attachment.
                let slot = slots
                    .iter()
                    .zip(&ends)
                    .position(|(d, &end)| d == &desc && end < first)
                    .unwrap_or_else(|| {
                        slots.push(desc);
                        ends.push(last);
                        slots.len() - 1
                    });
                ends[slot] = last;
                lifetimes.push(Lifetime {
                    name,
                    slot,
                    first,
                    last,
                });
            }
        }
        Ok(Plan {
            steps,
            slots,
            lifetimes,
        })
    }

    fn include(
        &self,
        name: R,
        visiting: &mut [bool],
        ordered: &mut Vec<usize>,
    ) -> Result<(), GraphError<P, R>> {
        if self.inputs.contains(&name) {
            return Ok(());
        }
        let i = self
            .steps
            .iter()
            .position(|s| s.writes.iter().any(|(r, _)| *r == name))
            .ok_or(GraphError::Missing(name))?;
        if ordered.contains(&i) {
            return Ok(());
        }
        let step = &self.steps[i];
        if visiting[i] {
            return Err(GraphError::Cycle(step.pass));
        }
        visiting[i] = true;
        for &read in &step.reads {
            self.include(read, visiting, ordered)?;
        }
        visiting[i] = false;
        ordered.push(i);
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::Storage::{Owned, Temporary};
    use super::*;

    #[test]
    fn prunes_unseen_views_and_shares_only_disjoint_compatible_images() {
        let mut g = Graph::new(&["scene"]);
        g.add("display", &["graded", "glow"], &[("canvas", Owned)]);
        g.add("grade", &["blur"], &[("graded", Temporary(8))]);
        g.add(
            "extract",
            &["scene"],
            &[("bright", Temporary(8)), ("glow", Temporary(8))],
        );
        g.add("blur", &["bright"], &[("blur", Temporary(8))]);
        g.add("unused", &["scene"], &[("spare", Temporary(4))]);
        let plan = g.compile(&["canvas"]).unwrap();
        assert_eq!(
            plan.steps().iter().map(|s| s.pass).collect::<Vec<_>>(),
            ["extract", "blur", "grade", "display"]
        );
        assert_eq!(plan.slots(), [8, 8, 8]);
        assert_eq!(plan.slot("bright"), plan.slot("graded"));
        assert_ne!(plan.slot("glow"), plan.slot("graded"));
        assert_ne!(plan.slot("blur"), plan.slot("graded"));
        assert_eq!(plan.slot("spare"), None);
        let exported = g.compile(&["canvas", "bright"]).unwrap();
        assert_ne!(exported.slot("bright"), exported.slot("graded"));
        assert_eq!(exported.slots().len(), 4);
    }

    #[test]
    fn incompatible_formats_do_not_alias() {
        let mut graph = Graph::new(&[]);
        graph.add("depth", &[], &[("a", Temporary(4))]);
        graph.add("normals", &["a"], &[("b", Owned)]);
        graph.add("lighting", &["b"], &[("c", Temporary(8))]);
        assert_eq!(graph.compile(&["c"]).unwrap().slots(), [4, 8]);
    }

    #[test]
    fn rejects_invalid_schedules_before_allocating() {
        let mut graph: Graph<_, _, ()> = Graph::new(&["input"]);
        graph.add("read", &["b"], &[("a", Owned)]);
        assert_eq!(graph.compile(&["a"]).unwrap_err(), GraphError::Missing("b"));
        graph.add("cycle", &["a"], &[("b", Owned)]);
        assert_eq!(
            graph.compile(&["a"]).unwrap_err(),
            GraphError::Cycle("read")
        );
        graph.add("read", &[], &[("c", Owned)]);
        assert_eq!(
            graph.compile(&["a"]).unwrap_err(),
            GraphError::DuplicatePass("read")
        );
        let mut graph: Graph<_, _, ()> = Graph::new(&["input"]);
        graph.add("write", &[], &[("input", Owned)]);
        assert_eq!(
            graph.compile(&["input"]).unwrap_err(),
            GraphError::DuplicateWrite("input")
        );
    }
}
