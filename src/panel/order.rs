//! The order of the features' icons in the dock and in the Main Window, which
//! the player can change. `[dock] order` in config.toml keeps it, by the
//! features' lasting keys (see `screens::windows`).

/// All the features' keys, in the order `saved`. Keys it has that aren't a
/// feature's are ignored, and features it doesn't have, as one added since,
/// come last, in the default order: that of `all`.
pub fn sorted(saved: &[String], all: &[&'static str]) -> Vec<&'static str> {
    let mut order = Vec::with_capacity(all.len());
    let saved = (saved.iter()).filter_map(|key| all.iter().find(|k| *k == key));
    for key in saved.chain(all) {
        if !order.contains(key) {
            order.push(*key);
        }
    }
    order
}

/// What to save for `order`: nothing for the default one, so that a feature
/// added later has its own place in it.
pub fn to_save(order: &[&'static str], all: &[&'static str]) -> Vec<String> {
    if order == all {
        return Vec::new();
    }
    order.iter().map(|key| key.to_string()).collect()
}

/// `order` with the one at `from` moved to `to`: those between make room.
pub fn moved<T: Copy>(order: &[T], from: usize, to: usize) -> Vec<T> {
    let mut order = order.to_vec();
    if from < order.len() {
        let one = order.remove(from);
        order.insert(to.min(order.len()), one);
    }
    order
}

#[cfg(test)]
mod tests {
    use super::*;

    const ALL: [&str; 4] = ["map", "intel", "intel-scanner", "assets"];

    fn saved(keys: &[&str]) -> Vec<String> {
        keys.iter().map(|k| k.to_string()).collect()
    }

    #[test]
    fn the_saved_order_is_kept() {
        assert_eq!(sorted(&[], &ALL), ALL);
        let order = ["assets", "intel", "map", "intel-scanner"];
        assert_eq!(sorted(&saved(&order), &ALL), order);
        assert_eq!(sorted(&to_save(&order, &ALL), &ALL), order);
        // The default one isn't written.
        assert!(to_save(&ALL, &ALL).is_empty());
    }

    #[test]
    fn unknown_keys_are_ignored_and_missing_features_come_last() {
        let order = saved(&["assets", "wormholes", "intel", "assets"]);
        assert_eq!(
            sorted(&order, &ALL),
            ["assets", "intel", "map", "intel-scanner"]
        );
    }

    #[test]
    fn the_others_make_room() {
        assert_eq!(moved(&[1, 2, 3, 4], 0, 2), [2, 3, 1, 4]);
        assert_eq!(moved(&[1, 2, 3, 4], 3, 0), [4, 1, 2, 3]);
        assert_eq!(moved(&[1, 2, 3, 4], 1, 1), [1, 2, 3, 4]);
        assert_eq!(moved(&[1, 2], 0, 9), [2, 1]);
        assert_eq!(moved(&[1, 2], 2, 0), [1, 2]);
    }
}
