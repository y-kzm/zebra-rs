use std::collections::HashMap;
use std::sync::{Arc, Weak};

use bgp_packet::BgpAttr;

/// The interning store hashes the whole `BgpAttr` (AS_PATH, communities,
/// …) on every received update — a profile of an 8×500k convergence put
/// the default SipHash at ~24% of daemon CPU. `BgpAttr` keys are
/// internal dedup keys, not attacker-chosen hash-table indices, so a
/// fast non-cryptographic hasher (ahash) is the right trade here.
type AttrHasher = ahash::RandomState;

/// The store is never swept below this size: a small table is cheaper
/// to leave alone than to scan.
const SWEEP_FLOOR: usize = 1024;

#[derive(Debug)]
pub struct BgpAttrStore {
    store: HashMap<BgpAttr, Weak<BgpAttr>, AttrHasher>,
    /// Table size at which the next insert sweeps dead entries first.
    sweep_at: usize,
}

impl Default for BgpAttrStore {
    fn default() -> Self {
        Self::new()
    }
}

impl BgpAttrStore {
    pub fn new() -> Self {
        Self {
            store: HashMap::with_hasher(AttrHasher::default()),
            sweep_at: SWEEP_FLOOR,
        }
    }

    pub fn intern(&mut self, attr: BgpAttr) -> Arc<BgpAttr> {
        if let Some(weak) = self.store.get(&attr)
            && let Some(rc) = weak.upgrade()
        {
            return rc;
        }
        // An entry outlives its last `Arc`: the map keeps the key (a
        // full `BgpAttr`) and the `Weak` keeps the allocation. Attribute
        // sets whose values keep changing — BGP-LS link attributes
        // carrying measured delay are re-originated every few seconds —
        // would otherwise grow the table without bound.
        if self.store.len() >= self.sweep_at {
            self.sweep();
        }
        let rc = Arc::new(attr.clone());
        self.store.insert(attr, Arc::downgrade(&rc));
        rc
    }

    /// Drop every entry no `Arc` refers to any more. The next sweep is
    /// due when the table has doubled over the live set, so the cost is
    /// amortized O(1) per insert and the table stays within twice the
    /// live entries (or `SWEEP_FLOOR`, whichever is larger).
    fn sweep(&mut self) {
        self.store.retain(|_, weak| weak.strong_count() > 0);
        self.sweep_at = self.store.len().saturating_mul(2).max(SWEEP_FLOOR);
    }

    pub fn len(&self) -> usize {
        self.store.len()
    }

    pub fn refcnt_all(&self) -> usize {
        self.store.values().filter(|w| w.strong_count() > 0).count()
    }

    pub fn iter(&self) -> impl Iterator<Item = (&BgpAttr, &Weak<BgpAttr>)> {
        self.store.iter()
    }
}

#[cfg(test)]
mod tests {
    use bgp_packet::Med;

    use super::*;

    fn attr(med: u32) -> BgpAttr {
        BgpAttr {
            med: Some(Med::new(med)),
            ..BgpAttr::new()
        }
    }

    #[test]
    fn equal_attrs_share_one_allocation() {
        let mut store = BgpAttrStore::new();
        let a = store.intern(attr(1));
        let b = store.intern(attr(1));
        assert!(Arc::ptr_eq(&a, &b));
        assert_eq!(store.len(), 1);
    }

    /// The churn that leaked: each value is interned, used, and dropped
    /// before the next arrives, so nothing stays live.
    #[test]
    fn dropped_attrs_do_not_accumulate() {
        let mut store = BgpAttrStore::new();
        for med in 0..100_000 {
            let _ = store.intern(attr(med));
        }
        assert_eq!(store.refcnt_all(), 0);
        assert!(
            store.len() <= SWEEP_FLOOR,
            "{} dead entries kept",
            store.len()
        );
    }

    #[test]
    fn live_attrs_survive_a_sweep() {
        let mut store = BgpAttrStore::new();
        let live: Vec<_> = (0..3000).map(|med| store.intern(attr(med))).collect();
        for med in 3000..100_000 {
            let _ = store.intern(attr(med));
        }
        assert_eq!(store.refcnt_all(), live.len());
        assert!(
            store.len() <= live.len() * 2 + 1,
            "{} entries for {} live",
            store.len(),
            live.len()
        );
        for (med, rc) in live.iter().enumerate() {
            assert!(Arc::ptr_eq(rc, &store.intern(attr(med as u32))));
        }
    }
}
