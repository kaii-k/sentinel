//! Behavioral rule mining with FP-Growth.

use serde::{Deserialize, Serialize};
use std::collections::HashMap;

/// A frequent set of items and the number of transactions containing it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Itemset {
    pub items: Vec<String>,
    pub support: usize,
}

/// A behavioral rule derived from a frequent itemset.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Rule {
    pub conditions: Vec<String>,
    pub action: String,
    pub support: usize,
    pub confidence: f64,
    pub lift: f64,
}

/// Generate condition-to-action rules from frequent itemsets and their supports.
pub fn rules(
    itemsets: &[Itemset],
    n_transactions: usize,
    min_confidence: f64,
    min_lift: f64,
) -> Vec<Rule> {
    if n_transactions == 0 {
        return Vec::new();
    }

    let supports: HashMap<Vec<String>, usize> = itemsets
        .iter()
        .map(|itemset| {
            let mut items = itemset.items.clone();
            items.sort();
            (items, itemset.support)
        })
        .collect();
    let mut candidates = Vec::new();

    for itemset in itemsets {
        let actions: Vec<&String> = itemset
            .items
            .iter()
            .filter(|item| item.starts_with("a:"))
            .collect();
        if actions.len() != 1 {
            continue;
        }

        let action = actions[0];
        if action == "a:won" || action == "a:lost" {
            continue;
        }

        let mut conditions: Vec<String> = itemset
            .items
            .iter()
            .filter(|item| item.as_str() != action.as_str())
            .cloned()
            .collect();
        if conditions.is_empty() || conditions.iter().any(|item| !item.starts_with("c:")) {
            continue;
        }
        conditions.sort();

        let mut itemset_key = itemset.items.clone();
        itemset_key.sort();
        let Some(&itemset_support) = supports.get(&itemset_key) else {
            continue;
        };
        let Some(&condition_support) = supports.get(&conditions) else {
            continue;
        };
        let Some(&action_support) = supports.get(&vec![(*action).clone()]) else {
            continue;
        };
        if condition_support == 0 || action_support == 0 {
            continue;
        }

        let confidence = itemset_support as f64 / condition_support as f64;
        let lift = confidence / (action_support as f64 / n_transactions as f64);
        if confidence >= min_confidence && lift >= min_lift {
            candidates.push(Rule {
                conditions,
                action: (*action).clone(),
                support: itemset_support,
                confidence,
                lift,
            });
        }
    }

    let mut retained = Vec::new();
    for (index, candidate) in candidates.iter().enumerate() {
        let redundant = candidates.iter().enumerate().any(|(other_index, other)| {
            if index == other_index
                || candidate.action != other.action
                || other.conditions.len() >= candidate.conditions.len()
                || candidate.confidence - other.confidence >= 0.05
            {
                return false;
            }
            other
                .conditions
                .iter()
                .all(|condition| candidate.conditions.binary_search(condition).is_ok())
        });
        if !redundant {
            retained.push(candidate.clone());
        }
    }

    retained.sort_by(|left, right| {
        let left_score = left.confidence * (left.support as f64 + 1.0).ln();
        let right_score = right.confidence * (right.support as f64 + 1.0).ln();
        right_score
            .total_cmp(&left_score)
            .then_with(|| left.conditions.cmp(&right.conditions))
            .then_with(|| left.action.cmp(&right.action))
    });
    retained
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
    use super::{Itemset, frequent_itemsets, rules};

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

    #[test]
    fn generated_rules_have_expected_confidence_and_lift() {
        let transactions = [
            ["c:eco", "c:map=Ascent", "a:plant=B"],
            ["c:eco", "c:map=Ascent", "a:plant=B"],
            ["c:eco", "c:map=Ascent", "a:plant=B"],
            ["c:eco", "c:map=Ascent", "a:plant=A"],
            ["c:half", "c:map=Ascent", "a:plant=A"],
            ["c:eco", "c:map=Bind", "a:plant=A"],
            ["c:half", "c:map=Bind", "a:plant=A"],
        ]
        .iter()
        .map(|transaction| transaction.iter().map(|item| (*item).to_owned()).collect())
        .collect::<Vec<Vec<String>>>();
        let itemsets = frequent_itemsets(&transactions, 1, 3);

        let generated = rules(&itemsets, transactions.len(), 0.7, 1.2);
        let rule = generated
            .iter()
            .find(|rule| {
                rule.action == "a:plant=B"
                    && rule.conditions == vec!["c:eco".to_owned(), "c:map=Ascent".to_owned()]
            })
            .expect("expected eco Ascent plant rule");

        assert!((rule.confidence - 0.75).abs() < 1e-10);
        assert!((rule.lift - 1.75).abs() < 1e-10);
        assert_eq!(rule.support, 3);
    }
}
