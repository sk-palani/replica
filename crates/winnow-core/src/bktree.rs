//! BK-tree over Hamming distance for 64-bit perceptual hashes.

use std::collections::VecDeque;

/// Node stores a hash and children keyed by distance to the parent.
#[derive(Debug, Clone)]
struct Node {
    hash: u64,
    /// Index into the parallel `items` slice when the tree was built.
    index: usize,
    children: Vec<(u32, Box<Node>)>,
}

/// BK-tree for `u64` hashes using Hamming distance.
#[derive(Debug, Default, Clone)]
pub struct BkTree {
    root: Option<Box<Node>>,
}

impl BkTree {
    pub fn new() -> Self {
        Self { root: None }
    }

    pub fn insert(&mut self, hash: u64, index: usize) {
        match &mut self.root {
            None => {
                self.root = Some(Box::new(Node {
                    hash,
                    index,
                    children: Vec::new(),
                }));
            }
            Some(root) => insert_into(root, hash, index),
        }
    }

    /// All item indices within `radius` (inclusive) of `query`.
    pub fn find(&self, query: u64, radius: u32) -> Vec<(usize, u32)> {
        let mut out = Vec::new();
        let Some(root) = &self.root else {
            return out;
        };
        let mut queue = VecDeque::from([root.as_ref()]);
        while let Some(node) = queue.pop_front() {
            let d = hamming(query, node.hash);
            if d <= radius {
                out.push((node.index, d));
            }
            let lo = d.saturating_sub(radius);
            let hi = d.saturating_add(radius);
            for (child_d, child) in &node.children {
                if *child_d >= lo && *child_d <= hi {
                    queue.push_back(child);
                }
            }
        }
        out
    }
}

fn insert_into(node: &mut Node, hash: u64, index: usize) {
    let d = hamming(node.hash, hash);
    if let Some((_, child)) = node.children.iter_mut().find(|(cd, _)| *cd == d) {
        insert_into(child, hash, index);
    } else {
        node.children.push((
            d,
            Box::new(Node {
                hash,
                index,
                children: Vec::new(),
            }),
        ));
    }
}

/// Hamming distance between two 64-bit values.
pub fn hamming(a: u64, b: u64) -> u32 {
    (a ^ b).count_ones()
}

/// Percent alike for a 64-bit dHash (SPEC glossary).
pub fn percent_alike(distance: u32) -> u32 {
    let d = distance.min(64);
    ((100.0 * (1.0 - f64::from(d) / 64.0)).round() as u32).min(100)
}

/// Named similarity thresholds from SPEC / ARCHITECTURE.
///
/// `Identical` is the same picture with only size or colour changed.
/// Looser stops stay to the right and only add matches.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SimilarityTier {
    Identical = 1,
    NearlyIdentical = 2,
    VerySimilar = 5,
    Similar = 8,
    LooselySimilar = 12,
}

impl SimilarityTier {
    pub fn radius(self) -> u32 {
        self as u32
    }

    pub fn label(self) -> &'static str {
        match self {
            Self::Identical => "Identical",
            Self::NearlyIdentical => "Nearly identical",
            Self::VerySimilar => "Very similar",
            Self::Similar => "Similar",
            Self::LooselySimilar => "Loosely similar",
        }
    }

    pub fn from_radius(radius: u32) -> Self {
        match radius {
            0..=1 => Self::Identical,
            2 => Self::NearlyIdentical,
            3..=5 => Self::VerySimilar,
            6..=8 => Self::Similar,
            _ => Self::LooselySimilar,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn hamming_and_percent() {
        assert_eq!(hamming(0, 0), 0);
        assert_eq!(percent_alike(0), 100);
        assert_eq!(percent_alike(32), 50);
        assert_eq!(percent_alike(64), 0);
    }

    #[test]
    fn finds_nearby_hashes() {
        let mut tree = BkTree::new();
        tree.insert(0b0000_0000, 0);
        tree.insert(0b0000_0001, 1);
        tree.insert(0b1111_0000, 2);
        let hits = tree.find(0b0000_0000, 1);
        let idxs: Vec<_> = hits.iter().map(|(i, _)| *i).collect();
        assert!(idxs.contains(&0));
        assert!(idxs.contains(&1));
        assert!(!idxs.contains(&2));
    }

    #[test]
    fn identical_sits_left_of_nearly_identical() {
        assert_eq!(SimilarityTier::Identical.radius(), 1);
        assert_eq!(SimilarityTier::Identical.label(), "Identical");
        assert_eq!(SimilarityTier::from_radius(1), SimilarityTier::Identical);
        assert_eq!(
            SimilarityTier::from_radius(2),
            SimilarityTier::NearlyIdentical
        );
        assert!(SimilarityTier::Identical.radius() < SimilarityTier::NearlyIdentical.radius());
    }
}
