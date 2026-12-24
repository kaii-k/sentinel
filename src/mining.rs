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
    pub wilson_lower: f64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub league_conf: Option<f64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub vs_league: Option<f64>,
}

/// A team-perspective round in the compact league baseline.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct LeagueRound {
    pub team: String,
    pub items: Vec<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub plant_time: Option<f32>,
}

/// A group of behavioral rules sharing the same conditions.
#[derive(Debug, Clone, Serialize)]
pub struct Signature {
    pub conditions: Vec<String>,
    pub actions: Vec<Rule>,
    pub score: f64,
}

/// Generate condition-to-action rules from frequent itemsets and their supports.
pub fn rules(
    itemsets: &[Itemset],
    n_transactions: usize,
    min_confidence: f64,
    min_lift: f64,
) -> Vec<Rule> {
    prune_redundant_rules(rules_for_league(
        itemsets,
        n_transactions,
        min_confidence,
        min_lift,
    ))
}

/// Generate rules without pruning near-duplicates before contextual filtering.
pub fn rules_for_league(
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
        if is_outcome_action(action) {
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
        let global_lift = confidence / (action_support as f64 / n_transactions as f64);
        let lift = context_lift(&conditions, action, confidence, &supports).unwrap_or(global_lift);
        if confidence >= min_confidence && lift >= min_lift {
            candidates.push(Rule {
                conditions,
                action: (*action).clone(),
                support: itemset_support,
                confidence,
                lift,
                wilson_lower: wilson_lower(confidence, condition_support),
                league_conf: None,
                vs_league: None,
            });
        }
    }

    candidates.sort_by(compare_rules);
    candidates
}

fn is_outcome_action(action: &str) -> bool {
    matches!(action, "a:won" | "a:lost" | "a:lost_opening") || action.starts_with("a:first_kill=")
}

fn prune_redundant_rules(candidates: Vec<Rule>) -> Vec<Rule> {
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

    retained.sort_by(compare_rules);
    retained
}

/// Attach comparisons against other teams and discard unsupported or common rules.
pub fn compare_to_league(rules: Vec<Rule>, league: &[LeagueRound], report_team: &str) -> Vec<Rule> {
    let eligible = rules
        .into_iter()
        .filter_map(|mut rule| {
            let mut support = 0;
            let mut action_support = 0;
            for round in league
                .iter()
                .filter(|round| !round.team.eq_ignore_ascii_case(report_team))
            {
                if rule
                    .conditions
                    .iter()
                    .all(|condition| round.items.contains(condition))
                {
                    support += 1;
                    if round.items.contains(&rule.action) {
                        action_support += 1;
                    }
                }
            }
            if support < 30 {
                return None;
            }

            let league_conf = action_support as f64 / support as f64;
            let vs_league = if league_conf == 0.0 {
                f64::INFINITY
            } else {
                rule.confidence / league_conf
            };
            if vs_league < 1.25 {
                return None;
            }

            rule.league_conf = Some(league_conf);
            rule.vs_league = Some(vs_league);
            Some(rule)
        })
        .collect();
    prune_redundant_rules(eligible)
}

fn context_lift(
    conditions: &[String],
    action: &str,
    confidence: f64,
    supports: &HashMap<Vec<String>, usize>,
) -> Option<f64> {
    let map = conditions
        .iter()
        .find(|condition| condition.starts_with("c:map="))?;
    let side = conditions
        .iter()
        .find(|condition| condition.starts_with("c:side="))?;
    let mut context = vec![map.clone(), side.clone()];
    context.sort();
    let context_support = *supports.get(&context)?;
    context.push(action.to_owned());
    context.sort();
    let context_action_support = *supports.get(&context)?;
    if context_support == 0 || context_action_support == 0 {
        return None;
    }
    Some(confidence / (context_action_support as f64 / context_support as f64))
}

/// Group rules by their conditions, ranked by their strongest rule score.
pub fn signatures(rules: &[Rule]) -> Vec<Signature> {
    let mut groups: HashMap<Vec<String>, Vec<Rule>> = HashMap::new();
    for rule in rules {
        if !rule
            .conditions
            .iter()
            .any(|condition| condition.starts_with("c:side="))
        {
            continue;
        }
        groups
            .entry(rule.conditions.clone())
            .or_default()
            .push(rule.clone());
    }

    let mut signatures: Vec<Signature> = groups
        .into_iter()
        .map(|(conditions, mut actions)| {
            actions.sort_by(compare_rules);
            Signature {
                score: actions
                    .iter()
                    .map(rule_score)
                    .fold(f64::NEG_INFINITY, f64::max),
                conditions,
                actions,
            }
        })
        .collect();
    signatures.sort_by(|left, right| {
        let left_best = left.actions.first();
        let right_best = right.actions.first();
        right
            .score
            .total_cmp(&left.score)
            .then_with(|| {
                right_best
                    .map(|rule| rule.wilson_lower)
                    .unwrap_or_default()
                    .total_cmp(&left_best.map(|rule| rule.wilson_lower).unwrap_or_default())
            })
            .then_with(|| {
                right_best
                    .map(|rule| rule.support)
                    .unwrap_or_default()
                    .cmp(&left_best.map(|rule| rule.support).unwrap_or_default())
            })
            .then_with(|| left.conditions.cmp(&right.conditions))
    });

    let mut retained: Vec<Signature> = Vec::new();
    for (index, signature) in signatures.iter().enumerate() {
        let redundant = signatures[..index].iter().any(|higher_ranked| {
            conditions_are_comparable(&signature.conditions, &higher_ranked.conditions)
                && signature.actions.iter().all(|action| {
                    higher_ranked
                        .actions
                        .iter()
                        .any(|higher_action| higher_action.action == action.action)
                })
        });
        if !redundant {
            retained.push(signature.clone());
        }
    }
    retained
}

fn conditions_are_comparable(left: &[String], right: &[String]) -> bool {
    left.iter().all(|condition| right.contains(condition))
        || right.iter().all(|condition| left.contains(condition))
}

pub(crate) fn compare_rules(left: &Rule, right: &Rule) -> std::cmp::Ordering {
    rule_score(right)
        .total_cmp(&rule_score(left))
        .then_with(|| right.wilson_lower.total_cmp(&left.wilson_lower))
        .then_with(|| right.support.cmp(&left.support))
        .then_with(|| left.conditions.cmp(&right.conditions))
        .then_with(|| left.action.cmp(&right.action))
}

fn rule_score(rule: &Rule) -> f64 {
    if let Some(vs_league) = rule.vs_league {
        if vs_league.is_infinite() {
            if rule.wilson_lower == 0.0 {
                0.0
            } else {
                f64::INFINITY
            }
        } else {
            rule.wilson_lower * vs_league.ln()
        }
    } else {
        rule.wilson_lower * rule.lift.ln().max(0.0) + 0.0001 * rule.support as f64
    }
}

fn wilson_lower(confidence: f64, n: usize) -> f64 {
    if n == 0 {
        return 0.0;
    }
    let n = n as f64;
    let z_squared = 1.96_f64 * 1.96;
    let denominator = 1.0 + z_squared / n;
    let center = confidence + z_squared / (2.0 * n);
    let margin = 1.96 * (confidence * (1.0 - confidence) / n + z_squared / (4.0 * n * n)).sqrt();
    (center - margin) / denominator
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
    use super::{
        Itemset, LeagueRound, Rule, compare_to_league, frequent_itemsets, rules, rules_for_league,
        signatures,
    };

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

    #[test]
    fn outcome_items_are_never_rule_actions() {
        let outcomes = ["a:won", "a:lost", "a:lost_opening", "a:first_kill=Jett"];
        let mut itemsets = vec![Itemset {
            items: vec!["c:eco".to_owned()],
            support: 10,
        }];
        for action in outcomes.into_iter().chain(["a:plant=B"]) {
            itemsets.push(Itemset {
                items: vec![action.to_owned()],
                support: 8,
            });
            itemsets.push(Itemset {
                items: vec!["c:eco".to_owned(), action.to_owned()],
                support: 6,
            });
        }

        let generated = rules(&itemsets, 10, 0.0, 0.0);

        assert!(generated.iter().any(|rule| rule.action == "a:plant=B"));
        assert!(generated.iter().all(|rule| {
            !matches!(rule.action.as_str(), "a:won" | "a:lost" | "a:lost_opening")
                && !rule.action.starts_with("a:first_kill=")
        }));
    }

    #[test]
    fn signatures_require_a_side_condition() {
        let make_rule = |conditions: Vec<&str>| Rule {
            conditions: conditions.into_iter().map(str::to_owned).collect(),
            action: "a:plant=B".to_owned(),
            support: 10,
            confidence: 0.8,
            lift: 1.5,
            wilson_lower: 0.6,
            league_conf: None,
            vs_league: None,
        };

        let signatures = signatures(&[
            make_rule(vec!["c:map=Ascent", "c:eco"]),
            make_rule(vec!["c:map=Ascent", "c:side=atk"]),
        ]);

        assert_eq!(signatures.len(), 1);
        assert!(
            signatures[0]
                .conditions
                .iter()
                .any(|condition| condition.starts_with("c:side="))
        );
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

    #[test]
    fn league_comparison_uses_other_teams_and_computes_relative_confidence() {
        let mut league: Vec<_> = (0..40)
            .map(|index| LeagueRound {
                team: "Other Team".to_owned(),
                items: if index < 20 {
                    vec!["c:eco".to_owned(), "a:plant=B".to_owned()]
                } else {
                    vec!["c:eco".to_owned()]
                },
                plant_time: None,
            })
            .collect();
        league.extend((0..40).map(|_| LeagueRound {
            team: "Report Team".to_owned(),
            items: vec!["c:eco".to_owned(), "a:plant=B".to_owned()],
            plant_time: None,
        }));
        let rule = Rule {
            conditions: vec!["c:eco".to_owned()],
            action: "a:plant=B".to_owned(),
            support: 32,
            confidence: 0.8,
            lift: 1.5,
            wilson_lower: 0.6,
            league_conf: None,
            vs_league: None,
        };

        let compared = compare_to_league(vec![rule], &league, "Report Team");

        assert_eq!(compared.len(), 1);
        assert_eq!(compared[0].league_conf, Some(0.5));
        assert_eq!(compared[0].vs_league, Some(1.6));
    }

    #[test]
    fn league_filter_runs_before_near_duplicate_pruning() {
        let itemsets = vec![
            Itemset {
                items: vec!["c:eco".to_owned()],
                support: 100,
            },
            Itemset {
                items: vec!["c:map=Ascent".to_owned()],
                support: 50,
            },
            Itemset {
                items: vec!["c:eco".to_owned(), "c:map=Ascent".to_owned()],
                support: 50,
            },
            Itemset {
                items: vec!["a:plant=B".to_owned()],
                support: 90,
            },
            Itemset {
                items: vec!["a:plant=B".to_owned(), "c:eco".to_owned()],
                support: 80,
            },
            Itemset {
                items: vec![
                    "a:plant=B".to_owned(),
                    "c:eco".to_owned(),
                    "c:map=Ascent".to_owned(),
                ],
                support: 41,
            },
        ];
        let league: Vec<_> = (0..120)
            .map(|index| {
                let mut items = vec!["c:eco".to_owned()];
                if index < 30 {
                    items.push("c:map=Ascent".to_owned());
                }
                if (30..107).contains(&index) {
                    items.push("a:plant=B".to_owned());
                }
                LeagueRound {
                    team: "Other Team".to_owned(),
                    items,
                    plant_time: None,
                }
            })
            .collect();

        let candidates = rules_for_league(&itemsets, 100, 0.65, 0.0);
        let eligible = compare_to_league(candidates, &league, "Report Team");

        assert_eq!(eligible.len(), 1);
        assert_eq!(
            eligible[0].conditions,
            vec!["c:eco".to_owned(), "c:map=Ascent".to_owned()]
        );
        assert!(
            eligible[0]
                .vs_league
                .is_some_and(|ratio| ratio.is_infinite())
        );
    }

    #[test]
    fn rules_use_map_and_side_baseline_for_contextual_lift() {
        let itemsets = vec![
            Itemset {
                items: vec!["c:map=Ascent".to_owned(), "c:side=atk".to_owned()],
                support: 8,
            },
            Itemset {
                items: vec![
                    "a:plant=B".to_owned(),
                    "c:map=Ascent".to_owned(),
                    "c:side=atk".to_owned(),
                ],
                support: 2,
            },
            Itemset {
                items: vec![
                    "c:eco".to_owned(),
                    "c:map=Ascent".to_owned(),
                    "c:side=atk".to_owned(),
                ],
                support: 4,
            },
            Itemset {
                items: vec![
                    "a:plant=B".to_owned(),
                    "c:eco".to_owned(),
                    "c:map=Ascent".to_owned(),
                    "c:side=atk".to_owned(),
                ],
                support: 3,
            },
            Itemset {
                items: vec!["a:plant=B".to_owned()],
                support: 15,
            },
        ];

        let generated = rules(&itemsets, 20, 0.0, 0.0);
        let rule = generated
            .iter()
            .find(|rule| {
                rule.action == "a:plant=B"
                    && rule.conditions.len() == 3
                    && rule.conditions.contains(&"c:eco".to_owned())
            })
            .expect("expected contextual plant rule");

        assert!((rule.confidence - 0.75).abs() < 1e-10);
        assert!((rule.lift - 3.0).abs() < 1e-10);
    }

    #[test]
    fn contextual_lift_falls_back_to_global_when_baseline_is_missing() {
        let itemsets = vec![
            Itemset {
                items: vec![
                    "a:plant=B".to_owned(),
                    "c:eco".to_owned(),
                    "c:map=Ascent".to_owned(),
                    "c:side=atk".to_owned(),
                ],
                support: 3,
            },
            Itemset {
                items: vec!["a:plant=B".to_owned()],
                support: 10,
            },
            Itemset {
                items: vec![
                    "c:eco".to_owned(),
                    "c:map=Ascent".to_owned(),
                    "c:side=atk".to_owned(),
                ],
                support: 4,
            },
        ];

        let generated = rules(&itemsets, 20, 0.0, 0.0);
        let rule = generated
            .iter()
            .find(|rule| rule.action == "a:plant=B")
            .expect("expected a plant rule using global lift fallback");

        assert!((rule.confidence - 0.75).abs() < 1e-10);
        assert!((rule.lift - 1.5).abs() < 1e-10);
    }

    #[test]
    fn rules_without_map_and_side_conditions_use_global_lift() {
        let itemsets = vec![
            Itemset {
                items: vec!["c:eco".to_owned()],
                support: 4,
            },
            Itemset {
                items: vec!["a:plant=B".to_owned(), "c:eco".to_owned()],
                support: 3,
            },
            Itemset {
                items: vec!["a:plant=B".to_owned()],
                support: 10,
            },
            Itemset {
                items: vec!["c:map=Ascent".to_owned(), "c:side=atk".to_owned()],
                support: 8,
            },
            Itemset {
                items: vec![
                    "a:plant=B".to_owned(),
                    "c:map=Ascent".to_owned(),
                    "c:side=atk".to_owned(),
                ],
                support: 2,
            },
        ];

        let generated = rules(&itemsets, 20, 0.0, 0.0);
        let rule = generated
            .iter()
            .find(|rule| rule.action == "a:plant=B" && rule.conditions == vec!["c:eco".to_owned()])
            .expect("expected a rule using global lift");

        assert!((rule.confidence - 0.75).abs() < 1e-10);
        assert!((rule.lift - 1.5).abs() < 1e-10);
    }

    #[test]
    fn wilson_lower_bound_for_eight_of_ten_is_about_point_four_nine() {
        let itemsets = vec![
            Itemset {
                items: vec!["c:condition".to_owned()],
                support: 10,
            },
            Itemset {
                items: vec!["a:plant=B".to_owned()],
                support: 8,
            },
            Itemset {
                items: vec!["a:plant=B".to_owned(), "c:condition".to_owned()],
                support: 8,
            },
        ];

        let generated = rules(&itemsets, 10, 0.0, 0.0);
        let rule = generated
            .iter()
            .find(|rule| rule.action == "a:plant=B")
            .expect("expected plant rule");
        assert!((rule.wilson_lower - 0.49).abs() < 0.01);
    }

    #[test]
    fn signatures_group_matching_conditions_and_use_the_best_rule_score() {
        let generated = vec![
            super::Rule {
                conditions: vec!["c:eco".to_owned(), "c:side=atk".to_owned()],
                action: "a:plant=B".to_owned(),
                support: 8,
                confidence: 0.8,
                lift: 1.5,
                wilson_lower: 0.5,
                league_conf: None,
                vs_league: None,
            },
            super::Rule {
                conditions: vec!["c:eco".to_owned(), "c:side=atk".to_owned()],
                action: "a:plant<40s".to_owned(),
                support: 7,
                confidence: 0.7,
                lift: 1.8,
                wilson_lower: 0.6,
                league_conf: None,
                vs_league: None,
            },
        ];

        let grouped = signatures(&generated);

        assert_eq!(grouped.len(), 1);
        assert_eq!(grouped[0].actions.len(), 2);
        assert_eq!(grouped[0].score, super::rule_score(&generated[1]));
    }

    #[test]
    fn signatures_drop_lower_ranked_comparable_groups_with_covered_actions() {
        let rules = vec![
            super::Rule {
                conditions: vec![
                    "c:eco".to_owned(),
                    "c:map=Ascent".to_owned(),
                    "c:side=atk".to_owned(),
                ],
                action: "a:plant=B".to_owned(),
                support: 16,
                confidence: 0.9,
                lift: 4.0,
                wilson_lower: 0.9,
                league_conf: None,
                vs_league: None,
            },
            super::Rule {
                conditions: vec![
                    "c:eco".to_owned(),
                    "c:map=Ascent".to_owned(),
                    "c:side=atk".to_owned(),
                ],
                action: "a:plant<40s".to_owned(),
                support: 16,
                confidence: 0.9,
                lift: 2.0,
                wilson_lower: 0.9,
                league_conf: None,
                vs_league: None,
            },
            super::Rule {
                conditions: vec!["c:eco".to_owned(), "c:side=atk".to_owned()],
                action: "a:plant=B".to_owned(),
                support: 18,
                confidence: 0.6,
                lift: 2.0,
                wilson_lower: 0.6,
                league_conf: None,
                vs_league: None,
            },
            super::Rule {
                conditions: vec![
                    "c:eco".to_owned(),
                    "c:map=Ascent".to_owned(),
                    "c:side=atk".to_owned(),
                ],
                action: "a:plant<40s".to_owned(),
                support: 10,
                confidence: 0.7,
                lift: 1.5,
                wilson_lower: 0.5,
                league_conf: None,
                vs_league: None,
            },
        ];

        let grouped = signatures(&rules);

        assert_eq!(grouped.len(), 1);
        assert_eq!(
            grouped[0].conditions,
            vec![
                "c:eco".to_owned(),
                "c:map=Ascent".to_owned(),
                "c:side=atk".to_owned()
            ]
        );
    }
}
