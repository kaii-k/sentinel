//! Behavioral rule mining with FP-Growth.

use std::collections::HashMap;

/// A frequent set of items and the number of transactions containing it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Itemset {
    pub items: Vec<String>,
    pub support: usize,
}

/// Find the frequent itemsets in a collection of transactions.
pub fn frequent_itemsets(
    transactions: &[Vec<String>],
    min_support: usize,
    max_len: usize,
) -> Vec<Itemset> {
    if max_len == 0 {
        return Vec::new();
    }

    let mut item_ids = HashMap::new();
    let mut item_names = Vec::new();
    let encoded_transactions: Vec<Vec<usize>> = transactions
        .iter()
        .map(|transaction| {
            let mut seen = std::collections::HashSet::new();
            transaction
                .iter()
                .filter_map(|item| {
                    if !seen.insert(item.as_str()) {
                        return None;
                    }
                    let next_id = item_names.len();
                    let id = *item_ids.entry(item.clone()).or_insert_with(|| {
                        item_names.push(item.clone());
                        next_id
                    });
                    Some(id)
                })
                .collect()
        })
        .collect();

    let weighted_paths: Vec<(Vec<usize>, usize)> = encoded_transactions
        .iter()
        .map(|transaction| (transaction.clone(), 1))
        .collect();
    let tree = FpTree::build(&weighted_paths, min_support, &item_names);
    let mut mined = Vec::new();
    mine(
        &tree,
        &mut Vec::new(),
        &item_names,
        min_support,
        max_len,
        &mut mined,
    );

    let mut itemsets: Vec<Itemset> = mined
        .into_iter()
        .map(|(ids, support)| Itemset {
            items: ids.into_iter().map(|id| item_names[id].clone()).collect(),
            support,
        })
        .collect();
    itemsets.sort_by(|left, right| {
        right
            .support
            .cmp(&left.support)
            .then_with(|| left.items.cmp(&right.items))
    });
    itemsets
}

struct Node {
    item: Option<usize>,
    count: usize,
    parent: Option<usize>,
    children: HashMap<usize, usize>,
}

struct FpTree {
    nodes: Vec<Node>,
    header: HashMap<usize, Vec<usize>>,
    supports: HashMap<usize, usize>,
}

impl FpTree {
    fn build(paths: &[(Vec<usize>, usize)], min_support: usize, item_names: &[String]) -> Self {
        let mut supports = HashMap::new();
        for (path, weight) in paths {
            for &item in path {
                *supports.entry(item).or_insert(0) += *weight;
            }
        }
        supports.retain(|_, count| *count >= min_support);

        let mut tree = Self {
            nodes: vec![Node {
                item: None,
                count: 0,
                parent: None,
                children: HashMap::new(),
            }],
            header: HashMap::new(),
            supports,
        };

        for (path, weight) in paths {
            let mut ordered: Vec<usize> = path
                .iter()
                .copied()
                .filter(|item| tree.supports.contains_key(item))
                .collect();
            ordered.sort_by(|left, right| {
                tree.supports[right]
                    .cmp(&tree.supports[left])
                    .then_with(|| item_names[*left].cmp(&item_names[*right]))
            });

            let mut parent = 0;
            for item in ordered {
                let child = if let Some(&child) = tree.nodes[parent].children.get(&item) {
                    child
                } else {
                    let child = tree.nodes.len();
                    tree.nodes.push(Node {
                        item: Some(item),
                        count: 0,
                        parent: Some(parent),
                        children: HashMap::new(),
                    });
                    tree.nodes[parent].children.insert(item, child);
                    tree.header.entry(item).or_default().push(child);
                    child
                };
                tree.nodes[child].count += *weight;
                parent = child;
            }
        }

        tree
    }
}

fn mine(
    tree: &FpTree,
    suffix: &mut Vec<usize>,
    item_names: &[String],
    min_support: usize,
    max_len: usize,
    output: &mut Vec<(Vec<usize>, usize)>,
) {
    let mut items: Vec<(usize, usize)> = tree
        .supports
        .iter()
        .map(|(&item, &support)| (item, support))
        .collect();
    items.sort_by(|(left_item, left_support), (right_item, right_support)| {
        left_support
            .cmp(right_support)
            .then_with(|| item_names[*left_item].cmp(&item_names[*right_item]))
    });

    for (item, support) in items {
        suffix.push(item);
        let mut itemset = suffix.clone();
        itemset.sort_by(|left, right| item_names[*left].cmp(&item_names[*right]));
        output.push((itemset, support));

        if suffix.len() < max_len {
            let mut conditional_paths = Vec::new();
            if let Some(nodes) = tree.header.get(&item) {
                for &node_index in nodes {
                    let mut path = Vec::new();
                    let mut parent = tree.nodes[node_index].parent;
                    while let Some(parent_index) = parent {
                        if let Some(parent_item) = tree.nodes[parent_index].item {
                            path.push(parent_item);
                        }
                        parent = tree.nodes[parent_index].parent;
                    }
                    if !path.is_empty() {
                        conditional_paths.push((path, tree.nodes[node_index].count));
                    }
                }
            }

            let conditional_tree = FpTree::build(&conditional_paths, min_support, item_names);
            if !conditional_tree.header.is_empty() {
                mine(
                    &conditional_tree,
                    suffix,
                    item_names,
                    min_support,
                    max_len,
                    output,
                );
            }
        }
        suffix.pop();
    }
}

#[cfg(test)]
mod tests {
    use super::{Itemset, frequent_itemsets};

    fn classic_transactions() -> Vec<Vec<String>> {
        [
            ["f", "a", "c", "d", "g", "i", "m", "p"].as_slice(),
            ["a", "b", "c", "f", "l", "m", "o"].as_slice(),
            ["b", "f", "h", "j", "o"].as_slice(),
            ["b", "c", "k", "s", "p"].as_slice(),
            ["a", "f", "c", "e", "l", "p", "m", "n"].as_slice(),
        ]
        .iter()
        .map(|transaction| transaction.iter().map(|item| (*item).to_owned()).collect())
        .collect()
    }

    fn has_itemset(itemsets: &[Itemset], expected: &[&str], support: usize) -> bool {
        let mut expected: Vec<&str> = expected.to_vec();
        expected.sort_unstable();
        itemsets.iter().any(|itemset| {
            itemset.support == support
                && itemset.items.iter().map(String::as_str).collect::<Vec<_>>() == expected
        })
    }

    #[test]
    fn mines_expected_itemsets_from_classic_dataset() {
        let itemsets = frequent_itemsets(&classic_transactions(), 3, 5);

        assert!(has_itemset(&itemsets, &["f"], 4));
        assert!(has_itemset(&itemsets, &["c"], 4));
        assert!(has_itemset(&itemsets, &["f", "c", "a", "m"], 3));
        assert!(has_itemset(&itemsets, &["c", "p"], 3));
    }

    #[test]
    fn every_mined_support_matches_brute_force_count() {
        let transactions = classic_transactions();
        let itemsets = frequent_itemsets(&transactions, 3, 5);

        for itemset in itemsets {
            let support = transactions
                .iter()
                .filter(|transaction| itemset.items.iter().all(|item| transaction.contains(item)))
                .count();
            assert_eq!(itemset.support, support, "itemset: {:?}", itemset.items);
        }
    }
}
