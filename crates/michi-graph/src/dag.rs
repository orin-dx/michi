//! A validated, acyclic graph and its queries.

use alloc::sync::Arc;
use alloc::vec;
use alloc::vec::Vec;
use core::borrow::Borrow;

use crate::algo::Csr;
use crate::builder::lookup;
use crate::graph::{EdgeKinds, Kept};
use crate::violation::Violations;
use crate::{GraphBuilder, NodeIx, Order, UnknownTargets};

/// A graph proven to have no cycles, with the edges validation kept and their kinds (`E`, `()` unless the graph used
/// kinds). Immutable; cheap to clone.
#[derive(Debug, Clone)]
pub struct Dag<K, E = ()> {
    keys: Arc<[K]>,
    by_key: Arc<[u32]>,
    prerequisites: Arc<Csr>,
    dependents: Arc<Csr>,
    order: Arc<[NodeIx]>,
    rank: Arc<[u32]>,
    by_rank: Arc<[u32]>,
    edges: Arc<EdgeKinds<E>>,
}

/// The layers of a [`Dag`]: layer 0 holds nodes without prerequisites, and a node's layer is one more than its deepest
/// prerequisite's. Nodes in one layer do not depend on each other.
///
/// **Unstable:** no consumer walks a dag by layers yet. Stable once a scheduler or renderer uses them.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Layers {
    nodes: Vec<NodeIx>,
    bounds: Vec<usize>,
}

impl Layers {
    /// Number of layers.
    #[must_use]
    pub fn len(&self) -> usize {
        self.bounds.len().saturating_sub(1)
    }

    /// Whether there are no layers (the dag is empty).
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.len() == 0
    }

    /// Layer `i`, in the dag's [`Order`].
    #[must_use]
    pub fn get(&self, i: usize) -> Option<&[NodeIx]> {
        let (&start, &end) = (self.bounds.get(i)?, self.bounds.get(i + 1)?);
        self.nodes.get(start..end)
    }

    /// Iterates the layers, first to last.
    pub fn iter(&self) -> impl Iterator<Item = &[NodeIx]> + '_ {
        (0..self.len()).filter_map(|i| self.get(i))
    }
}

impl<K: Ord + Clone> Dag<K> {
    /// Builds and validates in one call, for graphs without edge kinds where an unknown dependency is an error.
    ///
    /// # Errors
    ///
    /// [`Violations`] listing every problem when the nodes do not form a valid dag.
    pub fn from_nodes<I, D>(nodes: I, order: Order) -> Result<Self, Violations<K>>
    where
        I: IntoIterator<Item = (K, D)>,
        D: IntoIterator<Item = K>,
    {
        let nodes = nodes.into_iter();
        let mut b = GraphBuilder::<K>::with_capacity(nodes.size_hint().0);
        for (key, prerequisites) in nodes {
            let node = b.node(key);
            for p in prerequisites {
                b.depends_on(node, p, ());
            }
        }
        b.build(UnknownTargets::Error).validate(order)
    }
}

impl<K: Ord + Clone, E> Dag<K, E> {
    pub(crate) fn new(keys: Arc<[K]>, by_key: Arc<[u32]>, kept: Kept, order: Vec<NodeIx>, edges: EdgeKinds<E>) -> Self {
        Self {
            keys,
            by_key,
            prerequisites: Arc::new(kept.prerequisites),
            dependents: Arc::new(kept.dependents),
            order: Arc::from(order),
            rank: Arc::from(kept.rank),
            by_rank: Arc::from(kept.by_rank),
            edges: Arc::new(edges),
        }
    }

    /// Number of nodes.
    #[must_use]
    pub fn len(&self) -> usize {
        self.keys.len()
    }

    /// Whether the dag has no nodes.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.keys.is_empty()
    }

    /// The key of node `ix`.
    #[must_use]
    pub fn key(&self, ix: NodeIx) -> Option<&K> {
        self.keys.get(ix.u())
    }

    /// The node at declaration position `position`, for callers that keep per-node data in declaration order. Valid
    /// only for a dag whose graph had no duplicate declarations, which validation guarantees.
    #[must_use]
    pub fn node_at(&self, position: usize) -> Option<NodeIx> {
        if position < self.len() {
            u32::try_from(position).ok().map(NodeIx)
        } else {
            None
        }
    }

    /// The node with `key`.
    pub fn index_of<Q>(&self, key: &Q) -> Option<NodeIx>
    where
        K: Borrow<Q>,
        Q: Ord + ?Sized,
    {
        lookup(&self.keys, &self.by_key, key).map(NodeIx)
    }

    /// The nodes in topological order: the lexicographically smallest valid order under the dag's [`Order`].
    #[must_use]
    pub fn order(&self) -> &[NodeIx] {
        &self.order
    }

    /// The keys in topological order.
    pub fn keys_in_order(&self) -> impl Iterator<Item = &K> + '_ {
        self.order.iter().filter_map(|&ix| self.key(ix))
    }

    /// The nodes `ix` depends on, in the dag's [`Order`]. Empty for an index the dag does not have.
    #[must_use]
    pub fn prerequisites(&self, ix: NodeIx) -> &[NodeIx] {
        self.prerequisites.of(ix.u())
    }

    /// The nodes that depend on `ix`, in the dag's [`Order`]. Empty for an index the dag does not have.
    #[must_use]
    pub fn dependents(&self, ix: NodeIx) -> &[NodeIx] {
        self.dependents.of(ix.u())
    }

    /// The dag's layers. See [`Layers`].
    ///
    /// **Unstable:** no consumer walks a dag by layers yet. Stable once a scheduler or renderer uses them.
    #[must_use]
    pub fn layers(&self) -> Layers {
        let n = self.len();
        let mut depth = vec![0usize; n];
        for &ix in self.order.iter() {
            let d = self.prerequisites(ix).iter().filter_map(|p| depth.get(p.u())).max().map_or(0, |d| d + 1);
            if let Some(slot) = depth.get_mut(ix.u()) {
                *slot = d;
            }
        }
        let layers = depth.iter().max().map_or(0, |d| d + 1);
        let mut bounds = vec![0usize; layers + 1];
        for &d in &depth {
            if let Some(b) = bounds.get_mut(d + 1) {
                *b += 1;
            }
        }
        for i in 1..bounds.len() {
            let prev = bounds.get(i - 1).copied().unwrap_or(0);
            if let Some(b) = bounds.get_mut(i) {
                *b += prev;
            }
        }
        let mut cursor = bounds.clone();
        let mut nodes = vec![NodeIx(0); n];
        for &i in self.by_rank.iter() {
            let Some(&d) = depth.get(i as usize) else { continue };
            if let Some(c) = cursor.get_mut(d) {
                if let Some(slot) = nodes.get_mut(*c) {
                    *slot = NodeIx(i);
                }
                *c += 1;
            }
        }
        Layers { nodes, bounds }
    }

    /// The nodes that can start now: those for which `eligible(key)` holds and `satisfied(key)` holds for every
    /// prerequisite, in the dag's [`Order`]. One pass over the graph.
    ///
    /// Both closures are `Fn(&K) -> bool`, so a swapped call compiles and gives wrong results. `satisfied` is the
    /// first argument: "this prerequisite is done". `eligible` is the second: "this node may start". [`Dag::ready_by_edge`]
    /// takes them in the same order.
    ///
    /// When `satisfied` holds only for nodes that succeeded, a node behind a failure never becomes ready, so direct
    /// prerequisites are enough.
    pub fn ready<'a, S, R>(&'a self, satisfied: S, eligible: R) -> impl Iterator<Item = NodeIx> + 'a
    where
        S: Fn(&K) -> bool + 'a,
        R: Fn(&K) -> bool + 'a,
    {
        self.by_rank.iter().map(|&i| NodeIx(i)).filter(move |&ix| {
            self.key(ix).is_some_and(&eligible)
                && self.prerequisites(ix).iter().all(|&p| self.key(p).is_some_and(&satisfied))
        })
    }

    /// Every kept edge from `ix` to a prerequisite, with its kind, in the dag's [`Order`] (then by kind). A pair joined
    /// by several kinds appears once per kind; [`Dag::prerequisites`] lists each prerequisite once. Empty for an index
    /// the dag does not have.
    ///
    /// **Unstable:** no consumer reads edge kinds yet. Stable once a consumer schedules by edge kind.
    #[must_use]
    pub fn prerequisite_edges(&self, ix: NodeIx) -> &[(NodeIx, E)] {
        self.edges.of(ix.u())
    }

    /// Like [`Dag::ready`], with the same argument order (`satisfied` first, then `eligible`), but each prerequisite
    /// edge is judged with its kind: a node is ready when `eligible(key)` holds and `satisfied(prerequisite, kind)`
    /// holds for every kept edge. Use it when some kinds are met earlier than others, such as a publish that only
    /// needs its prerequisite's publish issued while a tag needs it confirmed. One pass over the graph.
    ///
    /// **Unstable:** no consumer schedules by edge kind yet, and the argument order has changed once. Stable once a
    /// consumer does.
    ///
    /// The closures differ in shape (`satisfied` takes the kind too), so the 0.7.0 order, `eligible` first, no longer
    /// compiles:
    ///
    /// ```compile_fail
    /// # use michi_graph::{Dag, Order};
    /// let dag = Dag::from_nodes([("a", vec![])], Order::Key).unwrap();
    /// let _ = dag.ready_by_edge(|_: &&str| true, |_: &&str, _: &()| true);
    /// ```
    ///
    /// ```
    /// # use michi_graph::{Dag, Order};
    /// let dag = Dag::from_nodes([("a", vec![]), ("b", vec!["a"])], Order::Key).unwrap();
    /// // `satisfied` first: only "a" is done. `eligible` second: only "b" may start.
    /// let ready: Vec<_> = dag.ready_by_edge(|p, ()| *p == "a", |k| *k == "b").collect();
    /// assert_eq!(ready, [dag.index_of("b").unwrap()]);
    /// ```
    pub fn ready_by_edge<'a, S, R>(&'a self, satisfied: S, eligible: R) -> impl Iterator<Item = NodeIx> + 'a
    where
        S: Fn(&K, &E) -> bool + 'a,
        R: Fn(&K) -> bool + 'a,
    {
        self.by_rank.iter().map(|&i| NodeIx(i)).filter(move |&ix| {
            self.key(ix).is_some_and(&eligible)
                && self
                    .prerequisite_edges(ix)
                    .iter()
                    .all(|(p, kind)| self.key(*p).is_some_and(|key| satisfied(key, kind)))
        })
    }

    /// Every node upstream of `roots`, not including the roots, in the dag's [`Order`].
    #[must_use]
    pub fn ancestors(&self, roots: &[NodeIx]) -> Vec<NodeIx> {
        self.closure(roots, &self.prerequisites)
    }

    /// Every node downstream of `roots`, not including the roots, in the dag's [`Order`].
    #[must_use]
    pub fn descendants(&self, roots: &[NodeIx]) -> Vec<NodeIx> {
        self.closure(roots, &self.dependents)
    }

    fn closure(&self, roots: &[NodeIx], next: &Csr) -> Vec<NodeIx> {
        let n = self.len();
        let mut seen = vec![false; n];
        let mut stack: Vec<NodeIx> = Vec::new();
        for r in roots {
            if let Some(s) = seen.get_mut(r.u()) {
                *s = true;
                stack.push(*r);
            }
        }
        let mut found = Vec::new();
        while let Some(ix) = stack.pop() {
            for &m in next.of(ix.u()) {
                if let Some(s) = seen.get_mut(m.u()) {
                    if !*s {
                        *s = true;
                        found.push(m);
                        stack.push(m);
                    }
                }
            }
        }
        found.sort_unstable_by_key(|ix| self.rank.get(ix.u()).copied().unwrap_or(u32::MAX));
        found
    }

    /// Each node's key with its prerequisites' keys, nodes and prerequisites sorted by key, isolated nodes included:
    /// a canonical form of the structure for callers that hash it with their own hasher.
    ///
    /// Ignores edge kinds `E` (a pair joined by several kinds appears once); use [`Dag::canonical_edges`] when edge
    /// kinds should be part of the canonical form.
    pub fn canonical(&self) -> impl Iterator<Item = (&K, Vec<&K>)> + '_ {
        self.by_key.iter().filter_map(move |&i| {
            let key = self.keys.get(i as usize)?;
            let mut prerequisites: Vec<&K> =
                self.prerequisites.of(i as usize).iter().filter_map(|&p| self.key(p)).collect();
            prerequisites.sort_unstable();
            Some((key, prerequisites))
        })
    }

    /// Each node's key with its kept prerequisite edges (`(prerequisite, kind)`), nodes sorted by key and edges sorted
    /// by prerequisite key then kind, isolated nodes included: a canonical form of a kinded dag for callers that hash
    /// it with their own hasher.
    ///
    /// **Unstable:** no consumer hashes a kinded dag yet. Stable once a consumer does.
    pub fn canonical_edges(&self) -> impl Iterator<Item = (&K, Vec<(&K, &E)>)> + '_
    where
        E: Ord,
    {
        self.by_key.iter().filter_map(move |&i| {
            let key = self.keys.get(i as usize)?;
            let mut edges: Vec<(&K, &E)> =
                self.edges.of(i as usize).iter().filter_map(|(p, kind)| Some((self.key(*p)?, kind))).collect();
            edges.sort_unstable();
            Some((key, edges))
        })
    }
}
