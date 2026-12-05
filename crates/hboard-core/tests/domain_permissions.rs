#![allow(clippy::unwrap_used, reason = "integration test assertions")]
//! Exhaustive checks of the finite domain-grant model.

use hboard_core::config::{
    domains::{
        effective_grant, item_allowance, session_may_claim, Domain, DomainGrants, DomainsFile,
    },
    workflows::Role,
};

const TOOLS: [&str; 3] = ["write", "test", "land"];
const KINDS: [&str; 3] = ["task", "release", "learning"];

fn subset(names: &[&str; 3], mask: usize) -> Vec<String> {
    names
        .iter()
        .enumerate()
        .filter(|(index, _)| mask & (1 << index) != 0)
        .map(|(_, name)| (*name).into())
        .collect()
}

#[test]
fn exhaustive_item_grants() {
    // Each dimension has eight subsets. Their Cartesian product includes
    // declared-empty, and the 65th state represents absent grants.
    let mut forms = (0..64)
        .map(|mask| {
            Some(DomainGrants {
                tools: subset(&TOOLS, mask & 7),
                writes: subset(&KINDS, mask >> 3),
                reads: Vec::new(),
            })
        })
        .collect::<Vec<_>>();
    forms.push(None);
    let role = |mask| Role {
        tools: subset(&TOOLS, mask),
        writes: subset(&KINDS, mask),
        ..serde_yaml::from_str("skill: test").unwrap()
    };
    let roles = [(7, role(7)), (5, role(5))];
    let names = ["code", "ops", "security"];
    let item_sets: Vec<_> = (1..8)
        .map(|mask| {
            let item = subset(&names, mask);
            let reverse = item.iter().cloned().rev().collect::<Vec<_>>();
            (mask, item, reverse)
        })
        .collect();
    let mut catalog = DomainsFile::default();
    catalog.domains.insert(
        "empty".into(),
        Domain {
            grants: Some(DomainGrants::default()),
            ..Domain::default()
        },
    );
    let mut count = 0;
    for (first, first_form) in forms.iter().enumerate() {
        for (second, second_form) in forms.iter().enumerate() {
            for (third, third_form) in forms.iter().enumerate() {
                let masks = [first, second, third];
                for (name, form) in names.iter().zip([first_form, second_form, third_form]) {
                    catalog.domains.insert(
                        (*name).into(),
                        Domain {
                            grants: form.clone(),
                            ..Domain::default()
                        },
                    );
                }
                for (mask, item, reverse) in &item_sets {
                    // Bitwise union gives an independent oracle for both dimensions.
                    let union = masks
                        .iter()
                        .enumerate()
                        .filter(|(index, _)| mask & (1 << index) != 0)
                        .fold(0, |union, (_, form)| {
                            union | if *form == 64 { 63 } else { *form }
                        });
                    let allowance = item_allowance(item, &catalog);
                    let mut with_empty = item.clone();
                    with_empty.push("empty".into());
                    assert_eq!(allowance, item_allowance(&with_empty, &catalog));
                    let mut with_absent = item.clone();
                    with_absent.push("default".into());
                    let widened = item_allowance(&with_absent, &catalog);
                    for (cap, role) in &roles {
                        let effective = effective_grant(role, item, &catalog);
                        assert_eq!(effective, effective_grant(role, reverse, &catalog));
                        for (index, (tool, kind)) in TOOLS.into_iter().zip(KINDS).enumerate() {
                            let bit = 1 << index;
                            let allowed_tool = union & bit != 0;
                            let allowed_kind = (union >> 3) & bit != 0;
                            assert_eq!(allowance.tools.allows(tool), allowed_tool);
                            assert_eq!(allowance.writes.allows(kind), allowed_kind);
                            assert_eq!(
                                effective.tools.allows(tool),
                                cap & bit != 0 && allowed_tool
                            );
                            assert_eq!(
                                effective.writes.allows(kind),
                                cap & bit != 0 && allowed_kind
                            );
                            assert!(widened.tools.allows(tool));
                            assert!(widened.writes.allows(kind));
                        }
                        count += 1;
                    }
                }
            }
        }
    }
    assert_eq!(count, 3_844_750);
}

#[test]
fn claim_requires_every_domain() {
    let code = vec!["code".into()];
    let both = vec!["code".into(), "ops".into()];
    assert!(session_may_claim(&code, &code));
    assert!(!session_may_claim(&code, &both));
    assert!(session_may_claim(&both, &both));
    assert!(session_may_claim(&both, &code));
    assert!(!session_may_claim(&[], &code));
}
