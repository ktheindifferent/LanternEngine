//! Allocation lifecycle helpers for native render targets.

use std::{collections::HashMap, hash::Hash};

/// Removes every cached target that `keep` no longer considers active.
///
/// Returning ownership keeps the bookkeeping independently testable while the
/// SDL-facing caller remains responsible for releasing backend objects.
pub(super) fn take_inactive_targets<K, V>(
    targets: &mut HashMap<K, V>,
    mut keep: impl FnMut(&K, &V) -> bool,
) -> Vec<(K, V)>
where
    K: Copy + Eq + Hash,
{
    let inactive: Vec<_> = targets
        .iter()
        .filter_map(|(key, value)| (!keep(key, value)).then_some(*key))
        .collect();
    inactive
        .into_iter()
        .filter_map(|key| targets.remove(&key).map(|value| (key, value)))
        .collect()
}

#[cfg(test)]
mod tests {
    use super::take_inactive_targets;
    use std::collections::{HashMap, HashSet};

    #[test]
    fn reconciliation_reports_and_removes_only_inactive_targets() {
        let mut targets = HashMap::from([(1, "one"), (2, "two"), (3, "three")]);
        let active = HashSet::from([2]);
        let mut removed = take_inactive_targets(&mut targets, |key, _| active.contains(key));
        removed.sort_unstable_by_key(|(key, _)| *key);

        assert_eq!(removed, vec![(1, "one"), (3, "three")]);
        assert_eq!(targets, HashMap::from([(2, "two")]));
    }

    #[test]
    fn empty_active_set_drains_every_target_exactly_once() {
        let mut targets = HashMap::from([(1, 10), (2, 20)]);
        let removed = take_inactive_targets(&mut targets, |_, _| false);

        assert_eq!(removed.len(), 2);
        assert!(targets.is_empty());
        assert!(take_inactive_targets(&mut targets, |_, _| false).is_empty());
    }
}
